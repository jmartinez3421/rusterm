//! Copia de la grilla visible en filas de tramos pintables. Puro.

use std::ops::RangeInclusive;

use alacritty_terminal::{
    event::EventListener,
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{
        Term,
        cell::{Cell, Flags},
        color::Colors,
        point_to_viewport,
    },
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};

use super::commands::{Prompt, prompts};
use crate::theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub undercurl: bool,
    pub strikeout: bool,
}

impl RunStyle {
    fn decorated(self) -> bool {
        self.underline || self.strikeout
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub col: usize,
    pub cells: usize,
    pub text: String,
    pub fg: Rgb,
    pub style: RunStyle,
    /// Carácter ancho, combinado o bajo el cursor: no se le añaden más celdas.
    isolated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub col: usize,
    pub cells: usize,
    pub color: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
    pub cells: usize,
    pub shape: CursorShape,
    pub color: Rgb,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub runs: Vec<Run>,
    pub fills: Vec<Fill>,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    /// Prompts que se ven.
    pub prompts: Vec<Prompt>,
    pub background: Rgb,
    pub cursor: Option<Cursor>,
    /// Celdas vacías desde el cursor hacia la derecha: el sitio que hay para una sugerencia.
    pub free_cells: usize,
    pub display_offset: usize,
    /// Líneas que hay por encima de la pantalla.
    pub history: usize,
}

/// Copia lo visible. Se llama con `Term` bloqueado, así que no hace nada más que copiar.
pub fn snapshot<T: EventListener>(term: &Term<T>, focused: bool) -> Snapshot {
    let content = term.renderable_content();
    let colors = content.colors;
    let background = theme::resolve(Color::Named(NamedColor::Background), colors);
    let mut rows = vec![Row::default(); term.screen_lines()];
    let top = -(content.display_offset as i32);
    let prompts = prompts(term, top, top + term.screen_lines() as i32 - 1);

    let shape = match content.cursor.shape {
        CursorShape::Hidden => None,
        _ if !focused => Some(CursorShape::HollowBlock),
        shape => Some(shape),
    };
    let mut cursor = shape
        .zip(point_to_viewport(
            content.display_offset,
            content.cursor.point,
        ))
        .filter(|(_, point)| point.line < rows.len())
        .map(|(shape, point)| Cursor {
            line: point.line,
            col: point.column.0,
            cells: 1,
            shape,
            color: theme::resolve(Color::Named(NamedColor::Cursor), colors),
        });

    for cell in content.display_iter {
        let Some(point) = point_to_viewport(content.display_offset, cell.point) else {
            continue;
        };
        let Some(row) = rows.get_mut(point.line) else {
            continue;
        };
        let selected = content.selection.is_some_and(|range| {
            range.contains(cell.point)
                || cell.flags.contains(Flags::WIDE_CHAR)
                    && range.contains(Point::new(cell.point.line, cell.point.column + 1))
        });
        let under = cursor
            .as_mut()
            .filter(|cursor| (cursor.line, cursor.col) == (point.line, point.column.0));
        let typed = prompts.iter().any(|prompt| prompt.typed(cell.point));
        push_cell(
            row,
            point.column.0,
            cell.cell,
            typed,
            selected,
            under,
            colors,
        );
    }
    rows.iter_mut().for_each(trim);

    let free_cells = if cursor.is_some() && content.display_offset == 0 {
        let point = content.cursor.point;
        let row = &term.grid()[point.line];
        (point.column.0..term.columns())
            .take_while(|column| row[Column(*column)].c == ' ')
            .count()
    } else {
        0
    };

    Snapshot {
        rows,
        prompts,
        background,
        cursor,
        free_cells,
        display_offset: content.display_offset,
        history: term.history_size(),
    }
}

/// Añade una celda a su fila.
fn push_cell(
    row: &mut Row,
    col: usize,
    cell: &Cell,
    typed: bool,
    selected: bool,
    cursor: Option<&mut Cursor>,
    colors: &Colors,
) {
    let flags = cell.flags;
    if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        return;
    }
    let cells = if flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };

    // Los colores que ponga el shell, por ejemplo al resaltar la sintaxis, mandan.
    let mut fg = if typed && cell.fg == Color::Named(NamedColor::Foreground) {
        theme::INPUT
    } else {
        theme::resolve(cell.fg, colors)
    };
    let mut bg = theme::resolve(cell.bg, colors);
    if flags.contains(Flags::DIM) {
        fg = theme::dim(fg);
    }
    if flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    if selected {
        bg = theme::SELECTION;
    }
    if bg != theme::resolve(Color::Named(NamedColor::Background), colors) {
        push_fill(&mut row.fills, col, cells, bg);
    }

    let mut isolated = cells == 2 || cell.zerowidth().is_some();
    if let Some(cursor) = cursor {
        cursor.cells = cells;
        if cursor.shape == CursorShape::Block {
            fg = bg;
            isolated = true;
        }
    }

    let style = RunStyle {
        bold: flags.contains(Flags::BOLD),
        italic: flags.contains(Flags::ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        undercurl: flags.contains(Flags::UNDERCURL),
        strikeout: flags.contains(Flags::STRIKEOUT),
    };
    let blank = flags.contains(Flags::HIDDEN) || matches!(cell.c, ' ' | '\t');
    if blank && !style.decorated() {
        // Un hueco no se ve: alarga el tramo abierto y, si sobra al final, se recorta.
        // Los tramos subrayados o tachados no: ahí el hueco sí se vería.
        if let Some(run) = open_run(&mut row.runs, col)
            && !run.style.decorated()
        {
            run.text.push(' ');
            run.cells += 1;
        }
        return;
    }
    let character = if blank { ' ' } else { cell.c };
    if !isolated
        && let Some(run) = open_run(&mut row.runs, col)
        && run.fg == fg
        && run.style == style
    {
        run.text.push(character);
        run.cells += 1;
        return;
    }
    let mut text = String::from(character);
    text.extend(cell.zerowidth().into_iter().flatten());
    row.runs.push(Run {
        col,
        cells,
        text,
        fg,
        style,
        isolated,
    });
}

/// Quita los huecos que sobran al final de cada tramo.
fn trim(row: &mut Row) {
    for run in &mut row.runs {
        if !run.style.decorated() {
            run.text.truncate(run.text.trim_end_matches(' ').len());
            if !run.isolated {
                run.cells = run.text.chars().count();
            }
        }
    }
}

/// Copia líneas de la grilla o del historial, se vean o no, sin cursor ni selección.
pub fn lines<T>(term: &Term<T>, range: RangeInclusive<i32>) -> Vec<Row> {
    let prompts = prompts(term, *range.start(), *range.end());
    let copy = |line: i32| {
        let mut row = Row::default();
        for col in 0..term.columns() {
            let cell = &term.grid()[Line(line)][Column(col)];
            let point = Point::new(Line(line), Column(col));
            let typed = prompts.iter().any(|prompt| prompt.typed(point));
            push_cell(&mut row, col, cell, typed, false, None, term.colors());
        }
        trim(&mut row);
        row
    };
    range.map(copy).collect()
}

/// Último tramo, si termina justo en `col` y admite más celdas.
fn open_run(runs: &mut [Run], col: usize) -> Option<&mut Run> {
    runs.last_mut()
        .filter(|run| !run.isolated && run.col + run.cells == col)
}

fn push_fill(fills: &mut Vec<Fill>, col: usize, cells: usize, color: Rgb) {
    match fills.last_mut() {
        Some(last) if last.color == color && last.col + last.cells == col => last.cells += cells,
        _ => fills.push(Fill { col, cells, color }),
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        event::VoidListener,
        grid::Scroll,
        index::Side,
        selection::{Selection, SelectionType},
        term::{Config, test::TermSize},
        vte::ansi::Processor,
    };

    use super::*;
    use crate::theme;

    fn term(input: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 3), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, input.as_bytes());
        term
    }

    fn runs(input: &str) -> Vec<(usize, usize, String)> {
        // Cursor oculto para que no parta tramos.
        let snapshot = snapshot(&term(&format!("\x1b[?25l{input}")), true);
        let row = snapshot.rows.into_iter().next().unwrap();
        row.runs
            .into_iter()
            .map(|run| (run.col, run.cells, run.text))
            .collect()
    }

    #[test]
    fn groups_cells_with_the_same_style() {
        assert_eq!(runs("hola que tal"), [(0, 12, "hola que tal".into())]);
        assert_eq!(runs("  a"), [(2, 1, "a".into())]);
        assert_eq!(
            runs("ab\x1b[31mcd"),
            [(0, 2, "ab".into()), (2, 2, "cd".into())]
        );
        assert_eq!(runs(""), []);
    }

    #[test]
    fn decorations_stop_where_the_program_stops_them() {
        for code in [4, 9] {
            assert_eq!(
                runs(&format!("\x1b[{code}mab\x1b[0m cd")),
                [(0, 2, "ab".into()), (3, 2, "cd".into())]
            );
            assert_eq!(
                runs(&format!("\x1b[{code}ma b \x1b[0m")),
                [(0, 4, "a b ".into())]
            );
        }
    }

    #[test]
    fn wide_and_combined_characters_get_their_own_run() {
        assert_eq!(
            runs("a日b"),
            [(0, 1, "a".into()), (1, 2, "日".into()), (3, 1, "b".into())]
        );
        assert_eq!(
            runs("ae\u{301}b"),
            [
                (0, 1, "a".into()),
                (1, 1, "e\u{301}".into()),
                (2, 1, "b".into())
            ]
        );
    }

    #[test]
    fn inverse_and_selection_paint_backgrounds() {
        let shot = snapshot(&term("\x1b[?25l\x1b[7mab"), true);
        assert_eq!(
            shot.rows[0].fills,
            [Fill {
                col: 0,
                cells: 2,
                color: theme::FOREGROUND
            }]
        );
        assert_eq!(shot.rows[0].runs[0].fg, theme::background());

        let mut term = term("\x1b[?25labcd");
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(1)),
            Side::Left,
        );
        selection.update(Point::new(Line(0), Column(2)), Side::Right);
        term.selection = Some(selection);
        assert_eq!(
            snapshot(&term, true).rows[0].fills,
            [Fill {
                col: 1,
                cells: 2,
                color: theme::SELECTION
            }]
        );
    }

    #[test]
    fn block_cursor_inverts_its_cell_only_when_focused() {
        let term = term("ab\x1b[1;1H");
        let shot = snapshot(&term, true);
        let cursor = shot.cursor.unwrap();
        assert_eq!((cursor.line, cursor.col, cursor.cells), (0, 0, 1));
        assert_eq!(cursor.shape, CursorShape::Block);
        assert_eq!(shot.rows[0].runs[0].text, "a");
        assert_eq!(shot.rows[0].runs[0].fg, theme::background());

        let shot = snapshot(&term, false);
        assert_eq!(shot.cursor.unwrap().shape, CursorShape::HollowBlock);
        assert_eq!(shot.rows[0].runs[0].text, "ab");
    }

    #[test]
    fn lines_out_of_view_can_be_copied() {
        let term = term("\x1b[31muno\x1b[0m  \r\n2\r\n3\r\n4\r\n5");
        let rows = lines(&term, -2..=-1);
        assert_eq!(rows[0].runs[0].text, "uno");
        assert_eq!(rows[0].runs[0].fg, theme::palette(1));
        assert_eq!(rows[1].runs[0].text, "2");
    }

    #[test]
    fn free_cells_stop_at_the_right_prompt() {
        assert_eq!(snapshot(&term("ab"), true).free_cells, 18);
        assert_eq!(
            snapshot(&term("ab\x1b[1;11Hx\x1b[1;3H"), true).free_cells,
            8
        );
        assert_eq!(snapshot(&term("ab\x1b[1;1H"), true).free_cells, 0);
        assert_eq!(snapshot(&term("\x1b[?25l"), true).free_cells, 0);
    }

    #[test]
    fn cursor_disappears_when_hidden_or_scrolled_away() {
        assert_eq!(snapshot(&term("a\x1b[?25l"), true).cursor, None);
        let mut term = term("1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_eq!(snapshot(&term, true).cursor.unwrap().line, 2);
        term.scroll_display(Scroll::Delta(3));
        let shot = snapshot(&term, true);
        assert_eq!(shot.cursor, None);
        assert_eq!(shot.rows[0].runs[0].text, "1");
    }
}
