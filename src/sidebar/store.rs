//! `state.toml`: Espacios, pines y sesiones entre reinicios.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::Context as _;
use gpui::{App, AppContext};
use serde::{Deserialize, Serialize};

use super::{
    split::{Axis, Pane, Split},
    workspace::{Space, SpaceColor, Tab, TabId, Workspace},
};

#[derive(Serialize, Deserialize)]
struct StateFile {
    #[serde(default)]
    current_space: usize,
    #[serde(default = "visible")]
    sidebar_visible: bool,
    #[serde(default)]
    zoom: f32,
    #[serde(default, rename = "space")]
    spaces: Vec<SpaceFile>,
}

fn visible() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct SpaceFile {
    name: String,
    #[serde(default)]
    color: SpaceColor,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// Posición de la fila activa: primero pines, luego sesiones.
    #[serde(skip_serializing_if = "Option::is_none")]
    active: Option<usize>,
    #[serde(default, rename = "pin", skip_serializing_if = "Vec::is_empty")]
    pins: Vec<TabFile>,
    #[serde(default, rename = "session", skip_serializing_if = "Vec::is_empty")]
    sessions: Vec<TabFile>,
    #[serde(default, rename = "split", skip_serializing_if = "Vec::is_empty")]
    splits: Vec<SplitFile>,
}

#[derive(Serialize, Deserialize)]
struct SplitFile {
    axis: Axis,
    /// Posiciones de sus filas: primero pines, luego sesiones.
    tabs: Vec<usize>,
    #[serde(default)]
    weights: Vec<f32>,
}

impl SplitFile {
    fn save(split: &Split, space: &Space) -> Self {
        let position = |pane: &Pane| space.tabs().position(|tab| tab.id == pane.tab);
        Self {
            axis: split.axis,
            tabs: split.panes().iter().filter_map(position).collect(),
            weights: split.panes().iter().map(|pane| pane.weight).collect(),
        }
    }

    /// Con identificadores provisionales: los asigna `Workspace::restore_split`.
    fn load(&self) -> Option<Split> {
        let panes = self.tabs.iter().enumerate().map(|(index, _)| Pane {
            tab: index as TabId,
            weight: self.weights.get(index).copied().unwrap_or(1.),
        });
        Split::new(self.axis, panes.collect())
    }
}

#[derive(Serialize, Deserialize)]
struct TabFile {
    /// Vacío en una sesión sin nombre propio.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
}

impl TabFile {
    fn save(tab: &Tab, command: Option<String>) -> Self {
        Self {
            name: tab.name.clone(),
            cwd: tab.cwd.clone(),
            command,
            icon: tab.icon.clone(),
        }
    }

    fn load(self) -> Tab {
        Tab {
            name: self.name,
            cwd: self.cwd,
            command: self.command,
            icon: self.icon,
            ..Default::default()
        }
    }
}

fn to_toml(workspace: &Workspace) -> anyhow::Result<String> {
    let spaces = workspace.spaces().iter().map(|space| SpaceFile {
        name: space.name.clone(),
        color: space.color,
        icon: space.icon.clone(),
        active: space
            .active()
            .and_then(|id| space.tabs().position(|tab| tab.id == id)),
        pins: space
            .pins
            .iter()
            .map(|tab| TabFile::save(tab, tab.command.clone()))
            .collect(),
        // Reabrir una sesión no debe volver a ejecutar nada.
        sessions: space
            .sessions
            .iter()
            .map(|tab| TabFile::save(tab, None))
            .collect(),
        splits: space
            .splits()
            .iter()
            .map(|split| SplitFile::save(split, space))
            .collect(),
    });
    Ok(toml::to_string(&StateFile {
        current_space: workspace.current(),
        sidebar_visible: workspace.sidebar_visible,
        zoom: workspace.zoom,
        spaces: spaces.collect(),
    })?)
}

fn from_toml(text: &str) -> anyhow::Result<Workspace> {
    let file: StateFile = toml::from_str(text)?;
    let mut restored = Vec::new();
    let spaces = file.spaces.into_iter().map(|space| {
        restored.push((space.active, space.splits));
        let mut loaded = Space::new(space.name, space.color);
        loaded.icon = space.icon;
        loaded.pins = space.pins.into_iter().map(TabFile::load).collect();
        loaded.sessions = space.sessions.into_iter().map(TabFile::load).collect();
        loaded
    });
    let mut workspace = Workspace::new(spaces.collect(), file.current_space, file.sidebar_visible);
    workspace.zoom = if file.zoom.is_finite() { file.zoom } else { 0. };
    for (index, (active, splits)) in restored.into_iter().enumerate() {
        for saved in splits {
            if let Some(split) = saved.load() {
                workspace.restore_split(index, split, &saved.tabs);
            }
        }
        if let Some(position) = active {
            workspace.restore_active(index, position);
        }
    }
    Ok(workspace)
}

/// Lee el estado. El segundo valor indica si se puede escribir encima sin perder nada.
fn load(path: &Path) -> (Workspace, bool) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (Workspace::default(), true);
        }
        Err(error) => {
            log::error!("no se pudo leer {}: {error}", path.display());
            return (Workspace::default(), false);
        }
    };
    match from_toml(&text) {
        Ok(workspace) => (workspace, true),
        Err(error) => {
            let backup = path.with_extension("toml.bak");
            log::error!(
                "{} no es válido, se aparta en {}: {error:#}",
                path.display(),
                backup.display()
            );
            (Workspace::default(), fs::rename(path, backup).is_ok())
        }
    }
}

/// Escribe en un archivo temporal y lo renombra: un corte nunca deja el estado a medias.
fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    let directory = path.parent().context("ruta sin carpeta")?;
    fs::create_dir_all(directory)?;
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

/// Lo pendiente de escribir y el archivo. Escribe siempre lo último, y de uno en uno.
struct Writer {
    path: PathBuf,
    pending: Mutex<Option<String>>,
    disk: Mutex<()>,
}

impl Writer {
    fn write_pending(&self) {
        let _disk = self.disk.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(text) = pending else { return };
        if let Err(error) = write(&self.path, &text) {
            log::error!("no se pudo guardar {}: {error:#}", self.path.display());
        }
    }
}

/// Guarda el estado en segundo plano, solo cuando cambia.
pub struct Store {
    saved: String,
    /// Ausente si no se puede escribir sin perder lo que hay.
    writer: Option<(Arc<Writer>, async_channel::Sender<()>)>,
}

impl Store {
    /// Lee el estado. Se llama antes de abrir la ventana.
    pub fn open(path: PathBuf, cx: &App) -> (Workspace, Self) {
        let (workspace, writable) = load(&path);
        let writer = writable.then(|| {
            let writer = Arc::new(Writer {
                path,
                pending: Mutex::default(),
                disk: Mutex::default(),
            });
            let (wake, awake) = async_channel::bounded(1);
            let background = writer.clone();
            cx.background_spawn(async move {
                while awake.recv().await.is_ok() {
                    background.write_pending();
                }
            })
            .detach();
            (writer, wake)
        });
        let saved = to_toml(&workspace).unwrap_or_default();
        (workspace, Self { saved, writer })
    }

    pub fn save(&mut self, workspace: &Workspace) {
        let Some((writer, wake)) = &self.writer else {
            return;
        };
        match to_toml(workspace) {
            Ok(text) if text != self.saved => {
                *writer
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(text.clone());
                // Lleno significa que ya hay un aviso sin atender: escribirá este mismo texto.
                let _ = wake.try_send(());
                self.saved = text;
            }
            Ok(_) => {}
            Err(error) => log::error!("no se pudo convertir el estado: {error:#}"),
        }
    }

    /// Escribe ya lo pendiente. Solo al salir: después no habría segundo plano que lo hiciera.
    pub fn flush(&self) {
        if let Some((writer, _)) = &self.writer {
            writer.write_pending();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::split::Edge, *};

    fn temporary(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("rust-term-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory.join("state.toml")
    }

    #[test]
    fn round_trip_keeps_everything_but_the_processes() {
        let mut workspace = Workspace::default();
        let id = workspace.open(None);
        workspace.pin(id, "api \"ñ\"".into(), Some("/srv/mi api".into()));
        workspace.set_tab_icon(id, Some("🚀".into()));
        workspace.set_space_icon(Some("house".into()));
        let session = workspace.open(Some("/tmp".into()));
        workspace.rename_tab(session, "pruebas");
        workspace.set_session_cwd(session, "/tmp/otro".into());
        workspace.set_session_cwd(id, "/no".into());
        workspace.open(None);
        workspace.activate(session);
        workspace.select_space(1);
        workspace.sidebar_visible = false;
        workspace.zoom = 2.;

        let loaded = from_toml(&to_toml(&workspace).unwrap()).unwrap();
        assert_eq!(loaded.current(), 1);
        assert!(!loaded.sidebar_visible);
        assert_eq!(loaded.zoom, 2.);
        let space = &loaded.spaces()[0];
        assert_eq!(space.name, "Personal");
        assert_eq!(space.icon.as_deref(), Some("house"));
        assert_eq!(space.pins[0].name, "api \"ñ\"");
        assert_eq!(space.pins[0].cwd, Some("/srv/mi api".into()));
        assert_eq!(space.pins[0].icon.as_deref(), Some("🚀"));
        assert_eq!(space.sessions.len(), 2);
        assert_eq!(space.sessions[0].name, "pruebas");
        assert_eq!(space.sessions[0].cwd, Some("/tmp/otro".into()));
        assert_eq!(space.active(), Some(space.sessions[0].id));
        assert!(space.tabs().all(|tab| !tab.live));
        assert_eq!(loaded.spaces()[1].active(), None);
    }

    #[test]
    fn splits_come_back_with_their_sizes() {
        let mut workspace = Workspace::default();
        let first = workspace.open(None);
        let second = workspace.open(None);
        workspace.pin(second, "b".into(), None);
        workspace.join(second, first, Edge::Top);
        workspace.change_split(|split| split.resize(0, 0.3));
        let loaded = from_toml(&to_toml(&workspace).unwrap()).unwrap();
        let space = loaded.space();
        let (pin, session) = (space.pins[0].id, space.sessions[0].id);
        assert_eq!(loaded.visible(), [pin, session]);
        let split = &space.splits()[0];
        assert_eq!(split.axis, Axis::Column);
        assert!((split.panes()[0].weight - 0.3).abs() < 0.001);
    }

    #[test]
    fn impossible_splits_are_ignored() {
        for tabs in ["[0]", "[0, 0]", "[0, 9]", "[0, 1, 0, 1, 0]"] {
            let text = format!(
                "[[space]]\nname='a'\n[[space.pin]]\nname='x'\n[[space.pin]]\nname='y'\n\
                 [[space.split]]\naxis='row'\ntabs={tabs}"
            );
            assert!(
                from_toml(&text).unwrap().space().splits().is_empty(),
                "{tabs}"
            );
        }
    }

    #[test]
    fn hand_written_files_can_omit_almost_everything() {
        let text = r#"
            current_space = 40
            [[space]]
            name = "Web"
            [[space.pin]]
            name = "dev"
            command = "pnpm dev"
        "#;
        let workspace = from_toml(text).unwrap();
        assert_eq!(workspace.current(), 0);
        assert!(workspace.sidebar_visible);
        assert_eq!(
            workspace.space().pins[0].command.as_deref(),
            Some("pnpm dev")
        );
        assert_eq!(from_toml("").unwrap().spaces().len(), 1);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_never_lost() {
        let path = temporary("roto");
        write(&path, "esto no es = = toml").unwrap();
        let (workspace, writable) = load(&path);
        assert_eq!(workspace, Workspace::default());
        assert!(writable);
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            "esto no es = = toml"
        );
    }

    #[test]
    fn an_unreadable_file_is_never_overwritten() {
        let path = temporary("ilegible");
        fs::create_dir_all(&path).unwrap();
        assert!(!load(&path).1);
    }

    #[test]
    fn writing_creates_the_folder_and_replaces_the_file() {
        let path = temporary("nuevo");
        assert_eq!(load(&path), (Workspace::default(), true));
        write(&path, "a = 1").unwrap();
        write(&path, "a = 2").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2");
        assert_eq!(
            fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1,
            "no quedan temporales"
        );
    }
}
