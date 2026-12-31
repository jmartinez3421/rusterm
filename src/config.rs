//! `config.toml`. Todo tiene un valor por defecto.

use std::{
    collections::BTreeMap,
    fs, io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use alacritty_terminal::vte::ansi::Rgb;
use anyhow::{Context as _, ensure};
use gpui::{App, Global};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;

use crate::theme;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub editor: Option<String>,
    /// Preguntar antes de cerrar algo que está en marcha.
    pub confirm_close: bool,
    /// Icono según el proyecto para las terminales que no tengan uno propio.
    pub auto_icons: bool,
    pub font: Font,
    pub background: Background,
    pub shell: Shell,
    /// Nombre de la acción -> atajo. Ver `app::bind_keys`.
    pub keys: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            editor: None,
            confirm_close: true,
            auto_icons: true,
            font: Font::default(),
            background: Background::default(),
            shell: Shell::default(),
            keys: BTreeMap::new(),
        }
    }
}

impl Global for Config {}

/// Puntos que se suman al tamaño de letra configurado.
#[derive(Clone, Copy, Default)]
pub struct Zoom(pub f32);

impl Global for Zoom {}

const FONT_SIZES: RangeInclusive<f32> = 6.0..=72.0;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Font {
    pub family: String,
    pub size: f32,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: "JetBrains Mono".to_owned(),
            size: 13.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Background {
    pub color: String,
    pub opacity: f32,
}

impl Default for Background {
    fn default() -> Self {
        let Rgb { r, g, b } = theme::DEFAULT_BACKGROUND;
        Self {
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            opacity: 1.,
        }
    }
}

impl Background {
    pub fn rgb(&self) -> Option<Rgb> {
        let digits = self.color.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        Some(theme::hex(u32::from_str_radix(digits, 16).ok()?))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shell {
    pub integration: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self { integration: true }
    }
}

impl Config {
    /// La configuración activa. En los tests, la de por defecto.
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    /// Tamaño de letra con el zoom aplicado.
    pub fn font_size(cx: &App) -> f32 {
        let zoom = cx.try_global::<Zoom>().copied().unwrap_or_default().0;
        (Self::get(cx).font.size + zoom).clamp(*FONT_SIZES.start(), *FONT_SIZES.end())
    }

    /// Limita un zoom para que siempre tenga efecto visible.
    pub fn clamp_zoom(&self, zoom: f32) -> f32 {
        zoom.clamp(
            FONT_SIZES.start() - self.font.size,
            FONT_SIZES.end() - self.font.size,
        )
    }

    /// Lee el archivo. Si no existe no es un error: se usan los valores por defecto.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn parse(text: &str) -> anyhow::Result<Self> {
        let config: Self = toml::from_str(text)?;
        config
            .background
            .rgb()
            .context("background.color debe tener la forma \"#14161b\"")?;
        ensure!(
            (0.0..=1.0).contains(&config.background.opacity),
            "background.opacity debe estar entre 0 y 1"
        );
        ensure!(
            FONT_SIZES.contains(&config.font.size),
            "font.size debe estar entre 6 y 72"
        );
        Ok(config)
    }
}

/// Avisa cuando cambia el archivo. Deja de hacerlo al soltar el vigilante.
///
/// Se vigila la carpeta, porque muchos editores guardan creando otro archivo y renombrándolo. Si
/// es un enlace, como en una carpeta de dotfiles, también la del archivo real.
pub fn watch(path: &Path) -> notify::Result<(RecommendedWatcher, async_channel::Receiver<()>)> {
    let (tx, rx) = async_channel::bounded(1);
    let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let names = [path.file_name(), real.file_name()].map(|name| name.map(ToOwned::to_owned));
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        let ours = |path: &PathBuf| names.contains(&path.file_name().map(ToOwned::to_owned));
        if !event.kind.is_access() && event.paths.iter().any(ours) {
            // Lleno significa que ya hay un aviso sin atender.
            let _ = tx.try_send(());
        }
    })?;
    let folders = [path.parent(), real.parent()];
    for (index, folder) in folders.iter().enumerate() {
        if let Some(folder) = folder
            && !folders[..index].contains(&Some(folder))
        {
            watcher.watch(folder, RecursiveMode::NonRecursive)?;
        }
    }
    Ok((watcher, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_example_is_the_default() {
        let mut example = Config::parse(include_str!("../docs/config.example.toml")).unwrap();
        for (name, keys) in std::mem::take(&mut example.keys) {
            let default = crate::app::SHORTCUTS
                .iter()
                .find(|(known, _)| *known == name);
            assert_eq!(default, Some(&(name.as_str(), keys.as_str())));
        }
        assert_eq!(example, Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn mistakes_are_reported() {
        for text in [
            "[font]\ntamaño = 3",
            "[font]\nsize = 0",
            "[background]\ncolor = 'rojo'",
            "[background]\ncolor = '#12345ñ'",
            "[background]\nopacity = 2",
            "editor = 3",
        ] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_missing_file_is_not_a_mistake() {
        assert_eq!(
            Config::load(Path::new("/no/existe")).unwrap(),
            Config::default()
        );
        assert!(Config::load(Path::new("/")).is_err());
    }

    #[test]
    fn saving_the_file_is_noticed() {
        let folder = std::env::temp_dir().join(format!("rusterm-{}-vigilar", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("config.toml");
        let (_watcher, changes) = watch(&path).unwrap();
        let noticed = || {
            (0..500).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                changes.try_recv().is_ok()
            })
        };
        fs::write(&path, "a").unwrap();
        assert!(noticed(), "archivo nuevo");
        // Como guardan muchos editores: escribir aparte y renombrar.
        fs::write(folder.join("otro"), "b").unwrap();
        while changes.try_recv().is_ok() {}
        fs::rename(folder.join("otro"), &path).unwrap();
        assert!(noticed(), "archivo sustituido");
        fs::remove_dir_all(&folder).unwrap();
    }
}
