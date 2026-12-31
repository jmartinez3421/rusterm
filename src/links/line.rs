//! Línea lógica de la grilla: las filas que el terminal partió por falta de ancho, unidas.

use std::ops::Range;

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{Term, cell::Flags},
};

use super::detect::{Candidate, Target};

/// Filas que se unen como mucho hacia cada lado.
const MAX_ROWS: i32 = 20;

pub struct LogicalLine {
    text: String,
    /// Celda en la que empieza cada carácter y su posición en `text`.
    cells: Vec<(usize, Point)>,
}

impl LogicalLine {
    pub fn at<T>(term: &Term<T>, point: Point) -> Option<Self> {
        let (top, bottom) = (term.topmost_line(), term.bottommost_line());
        if point.line < top || point.line > bottom || point.column >= term.columns() {
            return None;
        }
        let wraps = |line: Line| {
            term.grid()[line][term.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        };
        let mut start = point.line;
        while start > top && point.line - start < MAX_ROWS && wraps(start - 1i32) {
            start -= 1i32;
        }
        let mut end = point.line;
        while end < bottom && end - point.line < MAX_ROWS && wraps(end) {
            end += 1i32;
        }

        let mut line = Self {
            text: String::new(),
            cells: Vec::new(),
        };
        for row in start.0..=end.0 {
            for column in 0..term.columns() {
                let point = Point::new(Line(row), Column(column));
                let cell = &term.grid()[point];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                line.cells.push((line.text.len(), point));
                line.text.push(cell.c);
                line.text.extend(cell.zerowidth().into_iter().flatten());
            }
        }
        Some(line)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Posición en `text` de la celda. En la mitad derecha de un carácter ancho, la de este.
    pub fn offset(&self, point: Point) -> Option<usize> {
        let index = self.cells.partition_point(|(_, cell)| *cell <= point);
        Some(self.cells.get(index.checked_sub(1)?)?.0)
    }

    /// Primera y última celda de un tramo de `text`.
    pub fn cells(&self, range: Range<usize>) -> Option<(Point, Point)> {
        let mut cells = self
            .cells
            .iter()
            .filter(|(offset, _)| range.contains(offset))
            .map(|(_, point)| *point);
        let first = cells.next()?;
        Some((first, cells.next_back().unwrap_or(first)))
    }

    /// Enlace OSC 8 bajo la celda. Solo web: otros esquemas podrían abrir cualquier cosa.
    pub fn hyperlink<T>(&self, term: &Term<T>, point: Point) -> Option<Candidate> {
        let link = term.grid()[point].hyperlink()?;
        let uri = link.uri();
        if !uri.starts_with("https://") && !uri.starts_with("http://") {
            return None;
        }
        let same =
            |(_, cell): &&(usize, Point)| term.grid()[*cell].hyperlink().as_ref() == Some(&link);
        let index = self.cells.partition_point(|(_, cell)| *cell <= point) - 1;
        let before = self.cells[..index].iter().rev().take_while(same).count();
        let after = self.cells[index..].iter().take_while(same).count();
        let end = self
            .cells
            .get(index + after)
            .map_or(self.text.len(), |(offset, _)| *offset);
        Some(Candidate {
            range: self.cells[index - before].0..end,
            target: Target::Url(uri.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        event::VoidListener,
        term::{Config, test::TermSize},
        vte::ansi::Processor,
    };

    use super::{super::Probe, *};

    fn term(input: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(10, 4), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, input.as_bytes());
        term
    }

    fn point(line: i32, column: usize) -> Point {
        Point::new(Line(line), Column(column))
    }

    #[test]
    fn joins_wrapped_rows_and_maps_back_to_cells() {
        let term = term("a https://x.es/larga b");
        for start in [point(0, 5), point(1, 3)] {
            let link = Probe::new(&term, start).unwrap().resolve(None).unwrap();
            assert_eq!((link.start, link.end), (point(0, 2), point(1, 9)));
            assert_eq!(
                link.target,
                super::super::Target::Url("https://x.es/larga".into())
            );
        }
        assert!(Probe::new(&term, point(0, 1)).is_none());
        assert!(Probe::new(&term, point(9, 0)).is_none());
    }

    #[test]
    fn wide_characters_do_not_shift_the_cells() {
        let line = LogicalLine::at(&term("日本 ab"), point(0, 0)).unwrap();
        assert_eq!(line.offset(point(0, 1)), Some(0));
        assert_eq!(line.offset(point(0, 5)), Some("日本 ".len()));
        let start = "日本 ".len();
        assert_eq!(
            line.cells(start..start + 2),
            Some((point(0, 5), point(0, 6)))
        );
    }

    #[test]
    fn osc8_links_use_their_address_and_only_the_web() {
        let term = term(
            "\x1b]8;;https://a.b\x1b\\ver\x1b]8;;\x1b\\ \x1b]8;;ssh://x\x1b\\no\x1b]8;;\x1b\\",
        );
        let link = Probe::new(&term, point(0, 1))
            .unwrap()
            .resolve(None)
            .unwrap();
        assert_eq!((link.start, link.end), (point(0, 0), point(0, 2)));
        assert_eq!(link.target, super::super::Target::Url("https://a.b".into()));
        let other = Probe::new(&term, point(0, 4)).and_then(|probe| probe.resolve(None));
        assert_eq!(other, None);
    }
}
