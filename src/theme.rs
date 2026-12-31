//! Paleta ANSI y colores de la interfaz.

use std::sync::atomic::{AtomicU32, Ordering};

use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};
use gpui::Hsla;

pub const DEFAULT_BACKGROUND: Rgb = hex(0x14161b);
pub const FOREGROUND: Rgb = hex(0xd7dae0);
pub const CURSOR: Rgb = hex(0xd7dae0);
pub const SELECTION: Rgb = hex(0x33415c);
pub const MUTED: Rgb = hex(0x7d8390);
pub const MATCH: Rgb = hex(0x4d4322);
pub const CURRENT_MATCH: Rgb = hex(0x9a6b00);
pub const GHOST: Rgb = hex(0x6e7681);
pub const ERROR: Rgb = hex(0xf07178);

const ANSI: [Rgb; 16] = [
    hex(0x2a2e37),
    hex(0xf07178),
    hex(0x8ccf7e),
    hex(0xe5c76b),
    hex(0x6cb6ff),
    hex(0xc792ea),
    hex(0x6cd0ca),
    hex(0xc5c8d0),
    hex(0x676e7d),
    hex(0xff8b92),
    hex(0xa5e096),
    hex(0xf4d98b),
    hex(0x91caff),
    hex(0xdab0f5),
    hex(0x8be5df),
    hex(0xf2f4f8),
];

pub const fn hex(value: u32) -> Rgb {
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

/// Fondo elegido en `config.toml`, como 0xRRGGBB.
static BACKGROUND: AtomicU32 = AtomicU32::new(number(DEFAULT_BACKGROUND));

const fn number(color: Rgb) -> u32 {
    (color.r as u32) << 16 | (color.g as u32) << 8 | color.b as u32
}

pub fn set_background(color: Rgb) {
    BACKGROUND.store(number(color), Ordering::Relaxed);
}

pub fn background() -> Rgb {
    hex(BACKGROUND.load(Ordering::Relaxed))
}

/// Fondo aclarado hacia el color del texto, para que la interfaz siga al fondo elegido.
fn raised(percent: u16) -> Rgb {
    raise(background(), percent)
}

/// `from` aclarado hacia el color del texto.
fn raise(from: Rgb, percent: u16) -> Rgb {
    let to = FOREGROUND;
    let mix = |a: u8, b: u8| ((a as u16 * (100 - percent) + b as u16 * percent) / 100) as u8;
    Rgb {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
    }
}

/// Franja de lo que se escribe, sobre el fondo del terminal, que un programa puede cambiar.
pub fn prompt(background: Rgb) -> Rgb {
    raise(background, 6)
}

/// Línea entre una orden y la anterior.
pub fn divider(background: Rgb) -> Rgb {
    raise(background, 22)
}

pub fn sidebar() -> Rgb {
    raised(4)
}

pub fn hover() -> Rgb {
    raised(8)
}

pub fn active() -> Rgb {
    raised(13)
}

pub fn pressed() -> Rgb {
    raised(24)
}

/// Color por defecto para un índice de `Colors`: 0-255 más los nombrados a partir de 256.
pub fn palette(index: usize) -> Rgb {
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let index = index - 16;
            let level = |step: usize| {
                if step == 0 { 0 } else { (step * 40 + 55) as u8 }
            };
            Rgb {
                r: level(index / 36),
                g: level(index / 6 % 6),
                b: level(index % 6),
            }
        }
        232..=255 => {
            let gray = ((index - 232) * 10 + 8) as u8;
            Rgb {
                r: gray,
                g: gray,
                b: gray,
            }
        }
        _ if index == NamedColor::Background as usize => background(),
        _ if index == NamedColor::Cursor as usize => CURSOR,
        _ if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&index) => {
            dim(ANSI[index - NamedColor::DimBlack as usize])
        }
        _ if index == NamedColor::DimForeground as usize => dim(FOREGROUND),
        _ => FOREGROUND,
    }
}

/// Resuelve un color de celda, dando prioridad a los que el programa haya cambiado con OSC 4/10/11.
pub fn resolve(color: Color, overrides: &Colors) -> Rgb {
    let index = match color {
        Color::Spec(rgb) => return rgb,
        Color::Indexed(index) => index as usize,
        Color::Named(name) => name as usize,
    };
    overrides[index].unwrap_or_else(|| palette(index))
}

pub fn dim(color: Rgb) -> Rgb {
    let scale = |channel: u8| (channel as u16 * 2 / 3) as u8;
    Rgb {
        r: scale(color.r),
        g: scale(color.g),
        b: scale(color.b),
    }
}

pub fn hsla(color: Rgb) -> Hsla {
    gpui::rgb(number(color)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_follows_xterm_256() {
        assert_eq!(palette(16), hex(0x000000));
        assert_eq!(palette(196), hex(0xff0000));
        assert_eq!(palette(231), hex(0xffffff));
        assert_eq!(palette(232), hex(0x080808));
        assert_eq!(palette(255), hex(0xeeeeee));
    }

    #[test]
    fn resolve_prefers_program_overrides() {
        let mut colors = Colors::default();
        let red = Color::Named(NamedColor::Red);
        assert_eq!(resolve(red, &colors), ANSI[1]);
        colors[NamedColor::Red] = Some(hex(0x123456));
        assert_eq!(resolve(red, &colors), hex(0x123456));
    }
}
