//! Dónde empieza y acaba cada orden en la grilla.
//!
//! El shell avisa con OSC 133, pero un número de línea deja de valer en cuanto el historial se
//! llena o cambia el ancho. La marca se guarda en las propias celdas, que se mueven con el texto.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{Term, TermMode, cell::Flags},
};

use super::osc::OscMark;

/// Bit que Alacritty no usa. En la primera columna señala un prompt; en cualquier otra, que la
/// fila es la última de lo que se escribió y la salida empieza en la siguiente.
const MARK: Flags = Flags::from_bits_retain(1 << 15);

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
            OscMark::CommandStart | OscMark::Line { .. } => self.mark_prompt(term),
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
