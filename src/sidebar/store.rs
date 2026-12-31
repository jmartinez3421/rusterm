//! `state.toml`: Espacios y pines entre reinicios.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use gpui::{App, AppContext};
use serde::{Deserialize, Serialize};

use super::workspace::{Space, SpaceColor, Tab, Workspace};

#[derive(Serialize, Deserialize)]
struct StateFile {
    #[serde(default)]
    current_space: usize,
    #[serde(default = "visible")]
    sidebar_visible: bool,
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
    #[serde(default, rename = "pin", skip_serializing_if = "Vec::is_empty")]
    pins: Vec<PinFile>,
}

#[derive(Serialize, Deserialize)]
struct PinFile {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
}

fn to_toml(workspace: &Workspace) -> anyhow::Result<String> {
    let spaces = workspace.spaces().iter().map(|space| SpaceFile {
        name: space.name.clone(),
        color: space.color,
        icon: space.icon.clone(),
        pins: space
            .pins
            .iter()
            .map(|tab| PinFile {
                name: tab.name.clone(),
                cwd: tab.cwd.clone(),
                command: tab.command.clone(),
                icon: tab.icon.clone(),
            })
            .collect(),
    });
    Ok(toml::to_string(&StateFile {
        current_space: workspace.current(),
        sidebar_visible: workspace.sidebar_visible,
        spaces: spaces.collect(),
    })?)
}

fn from_toml(text: &str) -> anyhow::Result<Workspace> {
    let file: StateFile = toml::from_str(text)?;
    let spaces = file.spaces.into_iter().map(|space| {
        let mut loaded = Space::new(space.name, space.color);
        loaded.icon = space.icon;
        loaded.pins = space
            .pins
            .into_iter()
            .map(|pin| Tab {
                name: pin.name,
                cwd: pin.cwd,
                command: pin.command,
                icon: pin.icon,
                ..Default::default()
            })
            .collect();
        loaded
    });
    Ok(Workspace::new(
        spaces.collect(),
        file.current_space,
        file.sidebar_visible,
    ))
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

/// Guarda el estado en segundo plano, solo cuando cambia.
pub struct Store {
    saved: String,
    writer: Option<async_channel::Sender<String>>,
}

impl Store {
    /// Lee el estado. Se llama antes de abrir la ventana.
    pub fn open(path: PathBuf, cx: &App) -> (Workspace, Self) {
        let (workspace, writable) = load(&path);
        let writer = writable.then(|| {
            let (tx, rx) = async_channel::unbounded::<String>();
            cx.background_spawn(async move {
                while let Ok(mut text) = rx.recv().await {
                    while let Ok(newer) = rx.try_recv() {
                        text = newer;
                    }
                    if let Err(error) = write(&path, &text) {
                        log::error!("no se pudo guardar {}: {error:#}", path.display());
                    }
                }
            })
            .detach();
            tx
        });
        let saved = to_toml(&workspace).unwrap_or_default();
        (workspace, Self { saved, writer })
    }

    pub fn save(&mut self, workspace: &Workspace) {
        let Some(writer) = &self.writer else { return };
        match to_toml(workspace) {
            Ok(text) if text != self.saved => {
                // El otro extremo vive tanto como la app.
                let _ = writer.try_send(text.clone());
                self.saved = text;
            }
            Ok(_) => {}
            Err(error) => log::error!("no se pudo convertir el estado: {error:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("rust-term-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory.join("state.toml")
    }

    #[test]
    fn round_trip_keeps_pins_and_drops_sessions() {
        let mut workspace = Workspace::default();
        let id = workspace.open(None);
        workspace.pin(id, "api \"ñ\"".into(), Some("/srv/mi api".into()));
        workspace.set_tab_icon(id, Some("🚀".into()));
        workspace.set_space_icon(Some("house".into()));
        workspace.open(None);
        workspace.select_space(1);
        workspace.sidebar_visible = false;

        let loaded = from_toml(&to_toml(&workspace).unwrap()).unwrap();
        assert_eq!(loaded.current(), 1);
        assert!(!loaded.sidebar_visible);
        let space = &loaded.spaces()[0];
        assert_eq!(space.name, "Personal");
        assert!(space.sessions.is_empty());
        assert_eq!(space.pins[0].name, "api \"ñ\"");
        assert_eq!(space.pins[0].cwd, Some("/srv/mi api".into()));
        assert_eq!(space.pins[0].icon.as_deref(), Some("🚀"));
        assert_eq!(space.icon.as_deref(), Some("house"));
        assert!(!space.pins[0].live);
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
