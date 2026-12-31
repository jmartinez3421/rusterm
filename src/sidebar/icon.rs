//! Iconos de terminales y Espacios: uno de los incluidos o un emoji.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, ParentElement, Pixels, SharedString, Styled, div, svg};

macro_rules! icons {
    (offered: [$($offered:literal),* $(,)?], controls: [$($control:literal),* $(,)?] $(,)?) => {
        /// Iconos que se pueden elegir, de Lucide y Simple Icons, en el orden en que se ofrecen.
        pub const NAMES: &[&str] = &[$($offered),*];

        icons!(@files $($offered,)* $($control,)*);
    };
    (@files $($name:literal,)*) => {

        const FILES: &[(&str, &[u8])] = &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../../assets/icons/", $name, ".svg")),
        )),*];
    };
}

icons!(offered: [
    "terminal",
    "code",
    "braces",
    "bug",
    "git-branch",
    "database",
    "server",
    "cloud",
    "globe",
    "package",
    "container",
    "cpu",
    "hard-drive",
    "rocket",
    "flask-conical",
    "hammer",
    "wrench",
    "settings",
    "key",
    "lock",
    "shield",
    "folder",
    "file-text",
    "book",
    "pencil",
    "palette",
    "image",
    "music",
    "video",
    "gamepad-2",
    "briefcase",
    "house",
    "user",
    "users",
    "heart",
    "star",
    "flame",
    "zap",
    "coffee",
    "leaf",
    "tractor",
    "chart-line",
    "shopping-cart",
    "mail",
    "message-circle",
    "smartphone",
    "monitor",
    "bot",
    "bell", "brand-rust", "brand-node", "brand-bun", "brand-deno", "brand-typescript", "brand-react", "brand-dotnet", "brand-python", "brand-go", "brand-docker", "brand-flutter", "brand-ruby", "brand-php", "brand-swift",
], controls: ["x", "chevron-up", "chevron-down", "arrow-down-to-line", "square-arrow-out-up-right"]);

/// Más largo que cualquier emoji compuesto (familias, banderas).
const MAX_EMOJI_CHARS: usize = 12;

/// Da acceso a los iconos desde `svg()`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(known, _)| *known == path)
            .map(|(_, file)| Cow::Borrowed(*file)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(known, _)| known.starts_with(path))
            .map(|(known, _)| SharedString::from(*known))
            .collect())
    }
}

/// El texto, si sirve como icono. Letras sueltas no: suelen ser una pulsación perdida.
pub fn emoji(text: &str) -> Option<&str> {
    let text = text.trim();
    let valid = !text.is_ascii()
        && text.chars().count() <= MAX_EMOJI_CHARS
        && !text
            .chars()
            .any(|char| char.is_control() || char.is_alphabetic());
    valid.then_some(text)
}

/// Pinta uno de los iconos propios de la interfaz.
pub fn control(name: &str, size: Pixels, color: Hsla) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(size)
        .flex_none()
        .text_color(color)
}

/// Pinta un icono. `None` si no hay o si `state.toml` nombra uno que no existe.
pub fn render(icon: Option<&str>, size: Pixels, color: Hsla) -> Option<gpui::AnyElement> {
    let icon = icon?;
    if NAMES.contains(&icon) {
        let image = svg()
            .path(format!("icons/{icon}.svg"))
            .size(size)
            .flex_none()
            .text_color(color);
        return Some(image.into_any_element());
    }
    let text = div()
        .flex_none()
        .text_size(size * 0.9)
        .line_height(size)
        .child(emoji(icon)?.to_owned());
    Some(text.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_loaded() {
        for (path, _) in FILES {
            let name = path.trim_start_matches("icons/").trim_end_matches(".svg");
            let file = Assets.load(&format!("icons/{name}.svg")).unwrap().unwrap();
            assert!(file.starts_with(b"<svg"), "{name}");
        }
        assert_eq!(NAMES.len() % 7, 0, "la cuadrícula tiene siete columnas");
        assert!(Assets.load("icons/no.svg").unwrap().is_none());
    }

    #[test]
    fn only_emoji_like_text_is_accepted() {
        for text in ["🚀", "👩‍💻", "🇪🇸", "1️⃣", "★"] {
            assert_eq!(emoji(text), Some(text));
        }
        for text in ["", "a", "ñ", "7", "rocket", "\u{7}", "日本"] {
            assert_eq!(emoji(text), None, "{text}");
        }
    }
}
