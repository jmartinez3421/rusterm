//! Escáner de OSC 7 (directorio), OSC 133 (marcas del shell) y OSC 6973 (línea en edición, propia
//! de `assets/shell/zshenv.zsh`). Puro y tolerante a cortes.

use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

const MAX_OSC_LEN: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OscMark {
    Cwd(PathBuf),
    PromptStart,
    CommandStart,
    OutputStart,
    CommandEnd(Option<i32>),
    Line {
        key: String,
        /// El cursor está al final del texto.
        at_end: bool,
        text: String,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Osc,
    OscEscape,
}

/// Observa el flujo del PTY sin modificarlo. Guarda el estado entre lecturas.
#[derive(Default)]
pub struct OscScanner {
    state: State,
    payload: Vec<u8>,
    overflow: bool,
}

impl OscScanner {
    /// Avanza hasta la siguiente marca. El entero es la longitud consumida, terminador
    /// incluido. `None` significa que se han leído todos los bytes sin encontrar ninguna.
    pub fn next_mark(&mut self, bytes: &[u8]) -> Option<(usize, OscMark)> {
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            index += 1;
            match self.state {
                State::Ground => {
                    if byte != 0x1b {
                        index += bytes[index..].iter().position(|byte| *byte == 0x1b)?;
                        continue;
                    }
                    self.state = State::Escape;
                }
                State::Escape => self.after_escape(byte),
                State::Osc => match byte {
                    0x07 => {
                        if let Some(mark) = self.finish() {
                            return Some((index, mark));
                        }
                    }
                    0x1b => self.state = State::OscEscape,
                    // CAN y SUB cancelan la secuencia.
                    0x18 | 0x1a => self.state = State::Ground,
                    _ if self.payload.len() < MAX_OSC_LEN => self.payload.push(byte),
                    _ => self.overflow = true,
                },
                State::OscEscape if byte == b'\\' => {
                    if let Some(mark) = self.finish() {
                        return Some((index, mark));
                    }
                }
                State::OscEscape => self.after_escape(byte),
            }
        }
        None
    }

    fn after_escape(&mut self, byte: u8) {
        self.state = match byte {
            b']' => {
                self.payload.clear();
                self.overflow = false;
                State::Osc
            }
            0x1b => State::Escape,
            _ => State::Ground,
        };
    }

    fn finish(&mut self) -> Option<OscMark> {
        self.state = State::Ground;
        if self.overflow {
            return None;
        }
        parse(&self.payload)
    }
}

fn parse(payload: &[u8]) -> Option<OscMark> {
    if let Some(uri) = payload.strip_prefix(b"7;file://") {
        return file_path(uri).map(OscMark::Cwd);
    }
    if let Some(line) = payload.strip_prefix(b"6973;") {
        let mut parts = std::str::from_utf8(line).ok()?.splitn(3, ';');
        return Some(OscMark::Line {
            key: parts.next()?.to_owned(),
            at_end: parts.next()? == "1",
            text: parts.next()?.to_owned(),
        });
    }
    let mut parts = payload.strip_prefix(b"133;")?.split(|byte| *byte == b';');
    match parts.next()? {
        b"A" => Some(OscMark::PromptStart),
        b"B" => Some(OscMark::CommandStart),
        b"C" => Some(OscMark::OutputStart),
        b"D" => {
            Some(OscMark::CommandEnd(parts.next().and_then(|code| {
                std::str::from_utf8(code).ok()?.parse().ok()
            })))
        }
        _ => None,
    }
}

/// Ruta de una URL `file://`, sin ese prefijo. El nombre del equipo se ignora.
pub fn file_path(uri: &[u8]) -> Option<PathBuf> {
    let path = &uri[uri.iter().position(|byte| *byte == b'/')?..];
    Some(OsString::from_vec(percent_decode(path)).into())
}

fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let hex = |byte: u8| (byte as char).to_digit(16);
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let [first, tail @ ..] = rest {
        rest = tail;
        if *first == b'%'
            && let [high, low, after @ ..] = tail
            && let (Some(high), Some(low)) = (hex(*high), hex(*low))
        {
            decoded.push((high * 16 + low) as u8);
            rest = after;
        } else {
            decoded.push(*first);
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(chunks: &[&[u8]]) -> Vec<OscMark> {
        let mut scanner = OscScanner::default();
        let mut found = Vec::new();
        for chunk in chunks {
            let mut rest = *chunk;
            while let Some((consumed, mark)) = scanner.next_mark(rest) {
                found.push(mark);
                rest = &rest[consumed..];
            }
        }
        found
    }

    #[test]
    fn consumes_up_to_and_including_the_terminator() {
        let mut scanner = OscScanner::default();
        assert_eq!(
            scanner.next_mark(b"ab\x1b]133;A\x07$ "),
            Some((10, OscMark::PromptStart))
        );
        assert_eq!(
            scanner.next_mark(b"\x1b]133;B\x1b\\ls"),
            Some((9, OscMark::CommandStart))
        );
        assert_eq!(scanner.next_mark(b"ls"), None);
    }

    #[test]
    fn parses_every_mark() {
        assert_eq!(
            marks(&[b"\x1b]133;C;x=1\x07\x1b]133;D;1\x07\x1b]133;D\x07"]),
            [
                OscMark::OutputStart,
                OscMark::CommandEnd(Some(1)),
                OscMark::CommandEnd(None)
            ]
        );
        assert_eq!(
            marks(&[b"\x1b]7;file://mac/Users/a/mi%20app\x07\x1b]7;file:///tmp/%C3%B1\x07"]),
            [
                OscMark::Cwd("/Users/a/mi app".into()),
                OscMark::Cwd("/tmp/ñ".into())
            ]
        );
    }

    #[test]
    fn the_edited_line_may_contain_separators() {
        assert_eq!(
            marks(&[
                "\x1b]6973;k1;1;echo ñ; ls\x07".as_bytes(),
                b"\x1b]6973;k1\x07"
            ]),
            [OscMark::Line {
                key: "k1".into(),
                at_end: true,
                text: "echo ñ; ls".into()
            }]
        );
    }

    #[test]
    fn survives_being_split_byte_by_byte() {
        let bytes = b"\x1b]133;D;130\x1b\\";
        let chunks: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(marks(&chunks), [OscMark::CommandEnd(Some(130))]);
    }

    #[test]
    fn ignores_foreign_malformed_and_oversized_sequences() {
        assert_eq!(
            marks(&[b"\x1b]0;133;A\x07\x1b]7;http://x/y\x07\x1b[31m\x1b]133;Z\x07"]),
            []
        );
        let mut long = b"\x1b]7;file:///".to_vec();
        long.extend(std::iter::repeat_n(b'a', 100_000));
        long.extend(b"\x07\x1b]133;A\x07");
        assert_eq!(marks(&[&long]), [OscMark::PromptStart]);
        assert_eq!(
            marks(&[b"\x1b]7;file:///a\x1b]133;A\x07"]),
            [OscMark::PromptStart]
        );
    }
}
