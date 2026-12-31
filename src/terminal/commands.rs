//! Dónde empieza y acaba cada orden en la grilla.
//!
//! El shell avisa con OSC 133, pero un número de línea deja de valer en cuanto el historial se
//! llena o cambia el ancho. La marca se guarda en las propias celdas, que se mueven con el texto.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{Term, TermMode, cell::Flags},
    vte::ansi::{Color, NamedColor},
};

use super::osc::OscMark;

/// Bit que Alacritty no usa. En la primera columna señala un prompt; en cualquier otra, que la
/// fila es la última de lo que se escribió y la salida empieza en la siguiente.
const MARK: Flags = Flags::from_bits_retain(1 << 15);

/// Señala la última celda del prompt: lo que sigue lo escribe el usuario. No quedan bits libres,
/// así que va como color de subrayado, que no se pinta. Ningún programa puede enviar uno con
/// nombre.
const INPUT: Color = Color::Named(NamedColor::Foreground);

/// Una orden ejecutada, en líneas de la grilla. Sin salida, `output` es mayor que `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub prompt: i32,
    pub output: i32,
    pub end: i32,
}

/// Filas que puede ocupar un prompt con lo que se escribe en él.
const MAX_PROMPT_ROWS: i32 = 100;

/// Pone las marcas según llegan los avisos del shell.
#[derive(Default)]
pub struct Marker {
    pending: Pending,
}

/// Prompt anunciado pero aún sin pintar: su texto borraría la marca.
#[derive(Clone, Copy, Default)]
enum Pending {
    #[default]
    None,
    /// Señalado al final de la fila anterior, que ya no cambia y se desplaza con él.
    Below,
    /// No hay fila anterior, así que tampoco puede haberse desplazado.
    At(i32),
}

impl Marker {
    /// Se llama con todo lo anterior al aviso ya procesado.
    pub fn mark<T>(&mut self, term: &mut Term<T>, mark: &OscMark) {
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let cursor = term.grid().cursor.point.line.0;
        match mark {
            OscMark::PromptStart => {
                self.pending = if cursor > term.topmost_line().0 {
                    set(term, cursor - 1, term.last_column().0, true);
                    Pending::Below
                } else {
                    Pending::At(cursor)
                };
            }
            OscMark::CommandStart => {
                self.mark_prompt(term);
                let cursor = term.grid().cursor.point;
                if cursor.column > 0 {
                    term.grid_mut()[cursor.line][cursor.column - 1]
                        .set_underline_color(Some(INPUT));
                }
            }
            OscMark::Line { .. } => self.mark_prompt(term),
            OscMark::OutputStart => {
                self.mark_prompt(term);
                // Sin prompt cerca, la marca no serviría de nada.
                if find_up(term, cursor - 1, 0).is_some() {
                    set(term, cursor - 1, 1, true);
                }
            }
            _ => {}
        }
    }

    fn mark_prompt<T>(&mut self, term: &mut Term<T>) {
        let cursor = term.grid().cursor.point.line.0;
        let last = term.last_column().0;
        match std::mem::take(&mut self.pending) {
            Pending::None => {}
            Pending::Below => {
                if let Some(line) = find_up(term, cursor, last) {
                    set(term, line, last, false);
                    set(term, line + 1, 0, true);
                }
            }
            Pending::At(line) => set(term, line, 0, true),
        }
    }
}

fn is_marked<T>(term: &Term<T>, line: i32, column: usize) -> bool {
    term.grid()[Line(line)][Column(column)].flags.contains(MARK)
}

/// Fila marcada en `column` más cercana, de `line` hacia arriba.
fn find_up<T>(term: &Term<T>, line: i32, column: usize) -> Option<i32> {
    let top = term.topmost_line().0.max(line - MAX_PROMPT_ROWS);
    (top..=line)
        .rev()
        .find(|line| is_marked(term, *line, column))
}

fn set<T>(term: &mut Term<T>, line: i32, column: usize, marked: bool) {
    term.grid_mut()[Line(line)][Column(column)]
        .flags
        .set(MARK, marked);
}

/// Órdenes de la grilla y su historial, de más antigua a más reciente.
pub fn commands<T>(term: &Term<T>) -> Vec<Command> {
    let mut commands: Vec<Command> = Vec::new();
    // Prompt cuya última fila aún no ha aparecido.
    let mut open: Option<i32> = None;
    let marked = |line: i32, column: usize| is_marked(term, line, column);
    let mut finished = true;
    for line in term.topmost_line().0..=term.bottommost_line().0 {
        if marked(line, 0) {
            if let Some(last) = commands.last_mut().filter(|_| !finished) {
                last.end = line - 1;
                finished = true;
            }
            open = Some(line);
        }
        if let Some(prompt) = open
            && (1..term.columns()).any(|column| marked(line, column))
        {
            commands.push(Command {
                prompt,
                output: line + 1,
                end: line + 1,
            });
            open = None;
            finished = false;
        }
    }
    // La última sigue en marcha, o su shell no marca los prompts: llega hasta el cursor.
    if let Some(last) = commands.last_mut().filter(|_| !finished) {
        last.end = term.grid().cursor.point.line.0.max(last.output - 1);
    }
    commands
}

/// Filas de un prompt con lo escrito en él, se haya ejecutado o no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub first: i32,
    pub last: i32,
    /// Donde empieza lo que escribe el usuario, si el shell lo dice.
    pub input: Option<Point>,
}

impl Prompt {
    fn new<T>(term: &Term<T>, first: i32, last: i32) -> Self {
        let cells = (first..=last).flat_map(|line| {
            let row = &term.grid()[Line(line)];
            (0..term.columns()).map(move |column| (line, Column(column), &row[Column(column)]))
        });
        let input = cells
            .into_iter()
            .find(|(_, _, cell)| cell.underline_color() == Some(INPUT))
            .map(|(line, column, _)| Point::new(Line(line), column + 1));
        Self { first, last, input }
    }

    /// Si la celda la ha escrito el usuario.
    pub fn typed(&self, point: Point) -> bool {
        point.line.0 <= self.last && self.input.is_some_and(|input| point >= input)
    }
}

/// Prompts que se ven entre dos líneas, ambas incluidas. Solo mira cerca de ellas: se llama en
/// cada fotograma.
pub fn prompts<T>(term: &Term<T>, top: i32, bottom: i32) -> Vec<Prompt> {
    let mut prompts = Vec::new();
    let mut open: Option<i32> = None;
    // El primero puede empezar por encima de lo que se ve.
    for line in find_up(term, top, 0).unwrap_or(top)..=term.bottommost_line().0 {
        if is_marked(term, line, 0) {
            // Se abandonó sin ejecutar, por ejemplo con Ctrl+C.
            prompts.extend(open.map(|first| Prompt::new(term, first, line - 1)));
            open = Some(line);
        }
        if line > bottom
            && open.is_none_or(|first| first > bottom || line - first > MAX_PROMPT_ROWS)
        {
            open = None;
            break;
        }
        if let Some(first) = open
            && (1..term.columns()).any(|column| is_marked(term, line, column))
        {
            prompts.push(Prompt::new(term, first, line));
            open = None;
        }
    }
    // Se está escribiendo: llega hasta el cursor y lo que siga de su misma línea.
    if let Some(first) = open {
        let mut last = term.grid().cursor.point.line.0.max(first);
        let wraps = |line: i32| {
            term.grid()[Line(line)][term.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        };
        while last < term.bottommost_line().0 && wraps(last) {
            last += 1;
        }
        prompts.push(Prompt::new(term, first, last));
    }
    prompts.retain(|prompt| prompt.last >= top && prompt.first <= bottom);
    prompts
}

/// Orden cuya salida se está recorriendo, para dejarla fija arriba.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sticky {
    /// Donde empieza de verdad.
    pub prompt: i32,
    /// Sus líneas que se pintan sobre las primeras filas de la pantalla.
    pub first: i32,
    pub last: i32,
}

/// Filas que puede tapar como máximo una orden fija.
const MAX_STICKY_ROWS: i32 = 4;

/// Solo tras subir: al final, un programa puede estar pintando en la primera fila.
pub fn sticky<T>(term: &Term<T>) -> Option<Sticky> {
    let offset = term.grid().display_offset() as i32;
    let top = -offset;
    if offset == 0 || is_marked(term, top, 0) {
        return None;
    }
    let first = (term.topmost_line().0..top)
        .rev()
        .find(|line| is_marked(term, *line, 0))?;
    let ran = |line: &i32| (1..term.columns()).any(|column| is_marked(term, *line, column));
    let end = term.bottommost_line().0.min(first + MAX_PROMPT_ROWS);
    // Si no se ejecutó, lo que hay debajo no es su salida.
    let last = (first..=end)
        .take_while(|line| *line == first || !is_marked(term, *line, 0))
        .find(ran)?;
    let rows = (last - first + 1)
        .min(MAX_STICKY_ROWS)
        .min((term.screen_lines() as i32 / 3).max(1));
    // La orden siguiente la empuja hacia arriba al llegar.
    let shown = (1..rows)
        .find(|row| is_marked(term, top + row, 0))
        .unwrap_or(rows);
    Some(Sticky {
        prompt: first,
        first: first + rows - shown,
        last: first + rows - 1,
    })
}

/// Orden a la que se salta, contando desde la última. `None` es el final. Con la elegida fuera
/// de la vista se parte de lo que se ve: `lines` filas, `offset` por encima del final.
pub fn step(
    commands: &[Command],
    selected: Option<usize>,
    older: bool,
    offset: i32,
    lines: i32,
) -> Option<usize> {
    let back = |index: usize| commands.len() - 1 - index;
    let selected = selected.filter(|selected| {
        let command = commands.iter().rev().nth(*selected);
        command.is_some_and(|command| (-offset..lines - offset).contains(&command.prompt))
    });
    match (selected, older) {
        (Some(selected), true) => Some((selected + 1).min(commands.len() - 1)),
        (Some(selected), false) => selected.checked_sub(1),
        (None, _) if offset == 0 => (older && !commands.is_empty()).then_some(0),
        (None, true) => {
            let above = commands.iter().rposition(|it| it.prompt < -offset);
            (!commands.is_empty()).then(|| back(above.unwrap_or(0)))
        }
        (None, false) => commands.iter().position(|it| it.prompt > -offset).map(back),
    }
}

/// Orden contando desde la última, que es la 0.
pub fn nth_command<T>(term: &Term<T>, back: usize) -> Option<Command> {
    commands(term).into_iter().rev().nth(back)
}

/// Lo que escribió una orden, sin líneas vacías al final. `None` si no escribió nada.
pub fn output<T>(term: &Term<T>, command: &Command) -> Option<String> {
    if command.output > command.end {
        return None;
    }
    let start = Point::new(Line(command.output), Column(0));
    let end = Point::new(Line(command.end), term.last_column());
    let text = term.bounds_to_string(start, end);
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        event::VoidListener,
        grid::Scroll,
        term::{Config, test::TermSize},
        vte::ansi::Processor,
    };

    use super::{super::osc::OscScanner, *};

    struct Shell {
        term: Term<VoidListener>,
        parser: Processor,
        marker: Marker,
        scanner: OscScanner,
    }

    impl Shell {
        fn new(history: usize) -> Self {
            let config = Config {
                scrolling_history: history,
                ..Default::default()
            };
            Self {
                term: Term::new(config, &TermSize::new(20, 6), VoidListener),
                parser: Processor::new(),
                marker: Marker::default(),
                scanner: OscScanner::default(),
            }
        }

        fn feed(&mut self, text: &str) {
            let mut rest = text.as_bytes();
            while let Some((consumed, mark)) = self.scanner.next_mark(rest) {
                self.parser.advance(&mut self.term, &rest[..consumed]);
                self.marker.mark(&mut self.term, &mark);
                rest = &rest[consumed..];
            }
            self.parser.advance(&mut self.term, rest);
        }

        fn prompt(&mut self) {
            self.feed("\x1b]133;A\x07$ \x1b]133;B\x07");
        }

        fn run(&mut self, command: &str, output: &str) {
            self.prompt();
            self.feed(&format!(
                "{command}\r\n\x1b]133;C\x07{output}\x1b]133;D;0\x07"
            ));
        }

        fn outputs(&self) -> Vec<Option<String>> {
            commands(&self.term)
                .iter()
                .map(|command| output(&self.term, command))
                .collect()
        }
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn separates_the_output_of_each_command() {
        let mut shell = Shell::new(100);
        shell.run("ls", "a\r\nb\r\n");
        shell.run("true", "");
        shell.run("echo", "fin\r\n");
        shell.prompt();
        assert_eq!(shell.outputs(), [some("a\nb"), None, some("fin")]);
        assert_eq!(
            commands(&shell.term)[1],
            Command {
                prompt: 2,
                output: 3,
                end: 2
            }
        );
    }

    #[test]
    fn marks_survive_a_full_history_and_a_resize() {
        let mut shell = Shell::new(10);
        for index in 0..30 {
            shell.run(&format!("n{index}"), &format!("salida {index}\r\n"));
        }
        shell.prompt();
        let outputs = shell.outputs();
        assert_eq!(outputs.last(), Some(&some("salida 29")));
        assert!(outputs.len() >= 6, "{outputs:?}");
        assert!(outputs.iter().rev().enumerate().all(|(back, output)| {
            output.as_deref() == Some(format!("salida {}", 29 - back).as_str())
        }));

        shell.term.resize(TermSize::new(6, 6));
        assert_eq!(shell.outputs().last(), Some(&some("salida 29")));
        shell.term.resize(TermSize::new(30, 6));
        assert_eq!(shell.outputs().last(), Some(&some("salida 29")));
    }

    #[test]
    fn prompts_of_several_rows_scroll_while_they_are_drawn() {
        let mut shell = Shell::new(5);
        for index in 0..10 {
            shell.feed("\x1b]133;A\x07carpeta\r\nrama\r\n$ \x1b]133;B\x07");
            shell.feed(&format!("x\r\n\x1b]133;C\x07s{index}\r\n\x1b]133;D;0\x07"));
        }
        shell.prompt();
        assert_eq!(shell.outputs().last(), Some(&some("s9")));
        let last = *commands(&shell.term).last().unwrap();
        assert_eq!(last.output - last.prompt, 3);
    }

    #[test]
    fn a_running_command_reaches_the_cursor() {
        let mut shell = Shell::new(100);
        shell.prompt();
        shell.feed("make\r\n\x1b]133;C\x07uno\r\ndos");
        assert_eq!(shell.outputs(), [some("uno\ndos")]);
    }

    fn visible(shell: &Shell, top: i32, bottom: i32) -> Vec<(i32, i32)> {
        let prompts = prompts(&shell.term, top, bottom);
        prompts.iter().map(|it| (it.first, it.last)).collect()
    }

    #[test]
    fn prompts_cover_what_was_typed_and_nothing_else() {
        let mut shell = Shell::new(100);
        // Ocupa dos filas de 20 columnas.
        shell.run("echo 123456789 123456789", "x\r\n");
        shell.prompt();
        shell.feed("a medias^C\r\n");
        shell.prompt();
        assert_eq!(visible(&shell, 0, 5), [(0, 1), (3, 3), (4, 4)]);
        assert_eq!(visible(&shell, 1, 2), [(0, 1)], "empieza más arriba");
        assert_eq!(visible(&shell, 2, 2), []);
        assert_eq!(visible(&shell, 0, 0), [(0, 1)], "acaba más abajo");

        // Lo que se escribe puede ocupar varias filas, con el cursor en la primera.
        shell.feed("123456789 123456789 123\x1b[5;4H");
        assert_eq!(visible(&shell, 0, 5).last(), Some(&(4, 5)));
    }

    #[test]
    fn what_the_user_typed_is_told_apart_from_the_prompt() {
        let mut shell = Shell::new(100);
        // La orden sigue en la segunda fila.
        shell.run("echo 123456789 123456789", "x\r\n");
        shell.prompt();
        let typed = |shell: &Shell, line, column| {
            let prompts = prompts(&shell.term, 0, 5);
            let point = Point::new(Line(line), Column(column));
            prompts.iter().any(|prompt| prompt.typed(point))
        };
        assert!(!typed(&shell, 0, 1), "el prompt");
        assert!(typed(&shell, 0, 2) && typed(&shell, 1, 0));
        assert!(!typed(&shell, 2, 0), "la salida");
        assert!(typed(&shell, 3, 2), "lo que se está escribiendo");

        let columns = |shell: &Shell| {
            let prompts = prompts(&shell.term, shell.term.topmost_line().0, 5);
            prompts[0].input.map(|input| input.column.0)
        };
        shell.term.resize(TermSize::new(30, 6));
        assert_eq!(columns(&shell), Some(2), "se mueve con el texto");
    }

    #[test]
    fn a_running_command_has_no_prompt_below() {
        let mut shell = Shell::new(100);
        shell.prompt();
        shell.feed("make\r\n\x1b]133;C\x07uno\r\ndos\r\ntres");
        assert_eq!(visible(&shell, 0, 5), [(0, 0)]);
    }

    #[test]
    fn the_command_being_read_stays_on_top_until_the_next_one_pushes_it() {
        let mut shell = Shell::new(100);
        // Filas 0-1 la orden, 2-9 su salida, 10 la siguiente y 11-18 la suya.
        shell.run("echo 123456789 123456789", &"x\r\n".repeat(8));
        shell.run("dos", &"y\r\n".repeat(8));
        shell.prompt();
        let history = shell.term.history_size() as i32;
        let mut at = |row: i32| {
            shell.term.scroll_display(Scroll::Bottom);
            shell.term.scroll_display(Scroll::Delta(history - row));
            sticky(&shell.term).map(|it| {
                let line = |line: i32| line + history;
                (line(it.prompt), line(it.first), line(it.last))
            })
        };
        assert_eq!(at(0), None, "ya se ve");
        assert_eq!(at(1), Some((0, 0, 1)));
        assert_eq!(at(5), Some((0, 0, 1)));
        assert_eq!(at(9), Some((0, 1, 1)), "asoma la siguiente");
        assert_eq!(at(10), None);
        assert_eq!(at(11), Some((10, 10, 10)));
        assert_eq!(at(history), None, "al final no tapa nada");
    }

    #[test]
    fn an_abandoned_prompt_is_never_sticky() {
        let mut shell = Shell::new(100);
        shell.prompt();
        shell.feed(&"nada\r\n".repeat(12));
        shell.term.scroll_display(Scroll::Delta(2));
        assert_eq!(sticky(&shell.term), None);
    }

    #[test]
    fn stepping_starts_from_what_is_on_screen() {
        let command = |prompt| Command {
            prompt,
            output: prompt + 1,
            end: prompt + 9,
        };
        // Pantalla de 6 filas; la última orden empieza en la fila 0.
        let commands = [-30, -20, -10, 0].map(command);
        let step = |selected, older, offset| step(&commands, selected, older, offset, 6);
        assert_eq!(step(None, true, 0), Some(0));
        assert_eq!(step(None, false, 0), None);
        assert_eq!(step(Some(0), true, 0), Some(1));
        assert_eq!(step(Some(1), false, 10), Some(0));
        assert_eq!(step(Some(0), false, 0), None);
        assert_eq!(step(Some(3), true, 30), Some(3), "no hay más arriba");

        // A mano hasta la mitad de la salida de la segunda.
        for selected in [None, Some(0)] {
            assert_eq!(step(selected, true, 15), Some(2), "su propia orden");
            assert_eq!(step(selected, false, 15), Some(1), "la siguiente");
        }
        assert_eq!(step(None, true, 35), Some(3));
        assert_eq!(super::step(&[], None, true, 0, 6), None);
        assert_eq!(super::step(&[], None, true, 5, 6), None);
    }

    #[test]
    fn long_commands_and_full_screen_programs() {
        let mut shell = Shell::new(100);
        // La orden ocupa dos filas de 20 columnas.
        shell.run("echo 123456789 123456789", "x\r\n");
        shell.prompt();
        assert_eq!(shell.outputs(), [some("x")]);
        shell.feed("vim\r\n\x1b]133;C\x07\x1b[?1049h\x1b]133;A\x07otra\x1b]133;B\x07\x1b[?1049l");
        assert_eq!(shell.outputs().len(), 2);
    }
}
