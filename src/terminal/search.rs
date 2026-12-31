//! Búsqueda de texto en la grilla y su historial.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Direction, Line, Point},
    term::{
        Term,
        search::{RegexIter, RegexSearch},
    },
};

/// Líneas que se recorren con `Term` bloqueado de una vez.
const CHUNK: i64 = 500;
const MAX_MATCHES: usize = 10_000;

/// Coincidencia, con ambos extremos incluidos. Las líneas cuentan desde el principio del
/// historial, así que siguen valiendo cuando entra salida nueva por abajo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: (i64, usize),
    pub end: (i64, usize),
}

/// Recorre la grilla por trozos, para no tener bloqueado `Term` mientras tanto.
pub struct Searcher {
    regex: RegexSearch,
    next: i64,
}

impl Searcher {
    /// `None` si no hay nada que buscar. Sin mayúsculas en `text`, no las distingue.
    pub fn new(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let regex = RegexSearch::new(&regex::escape(text)).ok()?;
        Some(Self { regex, next: 0 })
    }

    /// Añade a `found` lo que haya en el siguiente trozo. Devuelve `false` al llegar al final.
    pub fn step<T>(&mut self, term: &Term<T>, found: &mut Vec<Match>) -> bool {
        let history = term.history_size() as i64;
        let bottom = term.bottommost_line().0 as i64;
        let first = self.next - history;
        if first > bottom || found.len() >= MAX_MATCHES {
            return false;
        }
        let last = (first + CHUNK).min(bottom);
        // Sin cortar una línea partida por falta de ancho.
        let end = term.line_search_right(Point::new(Line(last as i32), term.last_column()));
        let start = Point::new(Line(first as i32), Column(0));
        let absolute = |point: Point| (point.line.0 as i64 + history, point.column.0);
        found.extend(
            RegexIter::new(start, end, Direction::Right, term, &mut self.regex).map(|range| {
                Match {
                    start: absolute(*range.start()),
                    end: absolute(term.expand_wide(*range.end(), Direction::Right)),
                }
            }),
        );
        found.truncate(MAX_MATCHES);
        self.next = end.line.0 as i64 + history + 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        event::VoidListener,
        term::{Config, test::TermSize},
        vte::ansi::Processor,
    };

    use super::*;

    fn search(input: &str, text: &str) -> Vec<Match> {
        let mut term = Term::new(Config::default(), &TermSize::new(10, 4), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, input.as_bytes());
        let mut found = Vec::new();
        if let Some(mut searcher) = Searcher::new(text) {
            while searcher.step(&term, &mut found) {}
        }
        found
    }

    fn at(line: i64, from: usize, to: usize) -> Match {
        Match {
            start: (line, from),
            end: (line, to),
        }
    }

    #[test]
    fn finds_literal_text_with_smart_case() {
        let text = "Error (1)\r\nerror (1)";
        assert_eq!(search(text, "error"), [at(0, 0, 4), at(1, 0, 4)]);
        assert_eq!(search(text, "Error"), [at(0, 0, 4)]);
        assert_eq!(search(text, "(1)"), [at(0, 6, 8), at(1, 6, 8)]);
        assert_eq!(search(text, ""), []);
        assert_eq!(search(text, "(1"), [at(0, 6, 7), at(1, 6, 7)]);
    }

    #[test]
    fn finds_across_wrapped_rows_and_chunks() {
        let wrapped = Match {
            start: (0, 8),
            end: (1, 1),
        };
        assert_eq!(search("12345678abcd", "abcd"), [wrapped]);

        let lines: String = (0..1500).map(|line| format!("n{line}.\r\n")).collect();
        let found = search(&lines, "n");
        assert_eq!(found.len(), 1500);
        assert!(found.windows(2).all(|pair| pair[0].start < pair[1].start));
        assert_eq!(search(&lines, "n1234."), [at(1234, 0, 5)]);
    }

    #[test]
    fn wide_characters_are_covered_whole() {
        assert_eq!(search("a日b", "日"), [at(0, 1, 2)]);
    }
}
