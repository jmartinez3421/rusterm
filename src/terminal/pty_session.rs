//! Sesión de terminal: `Term`, su PTY y el ciclo de vida del shell.

use std::{
    borrow::Cow,
    collections::HashMap,
    env, fs,
    hash::{BuildHasher, Hasher, RandomState},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use alacritty_terminal::{
    event::{Event, WindowSize},
    grid::Dimensions,
    index::{Column, Point},
    sync::FairMutex,
    term::{Config, Term, cell::Flags},
    tty,
};
use gpui::{ClipboardItem, Context, EventEmitter, Task};

use super::osc::OscMark;
use super::pty_loop::{self, Channels, EventSink, Listener, Msg, PtyEvent, PtyHandle};

pub enum SessionEvent {
    Exited,
    Failed(String),
    TitleChanged,
    CwdChanged,
    /// Ha cambiado la línea que se está escribiendo, o ya no se está escribiendo ninguna.
    LineChanged,
    /// Se ejecuta la línea. Sin texto si solo se conoce por la grilla.
    CommandStarted(Option<String>),
    /// Ha terminado, con su código si el shell lo da.
    CommandEnded(Option<i32>),
    Bell,
}

/// Lo que se sabe de la línea de órdenes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// No se está editando, o el shell no informa.
    Unknown,
    /// Un shell sin integración marcó dónde empieza la entrada: hay que leerla de la grilla.
    /// La línea cuenta desde el principio del historial.
    Grid {
        line: i64,
        column: usize,
    },
    Editing {
        text: String,
        at_end: bool,
    },
    Running,
}

/// Tras una salida nueva se espera un poco: así una ráfaga cuesta una sola consulta.
const CWD_DELAY: Duration = Duration::from_millis(250);

struct GridSize(WindowSize);

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.0.num_lines as usize
    }

    fn columns(&self) -> usize {
        self.0.num_cols as usize
    }
}

pub struct PtySession {
    term: Arc<FairMutex<Term<Listener>>>,
    handle: PtyHandle,
    sink: EventSink,
    size: WindowSize,
    /// Lo que necesita el hilo. Se consume al lanzar el shell, cuando ya se conoce el tamaño.
    pending: Option<(tty::Options, Listener, std::sync::mpsc::Receiver<Msg>)>,
    title: Option<String>,
    cwd: Option<PathBuf>,
    cwd_refresh: Option<Task<()>>,
    line: Line,
    /// Clave que autentica los avisos de zsh. Ver `assets/shell/zshenv.zsh`.
    key: String,
    integrated: bool,
    _events: Task<()>,
}

impl EventEmitter<SessionEvent> for PtySession {}

impl PtySession {
    pub fn new(mut options: tty::Options, cx: &mut Context<Self>) -> Self {
        let key = random_key();
        options.env.insert("RUST_TERM_KEY".to_owned(), key.clone());
        let size = WindowSize {
            num_lines: 24,
            num_cols: 80,
            cell_width: 1,
            cell_height: 1,
        };
        let Channels {
            handle,
            sink,
            listener,
            messages,
            events,
        } = pty_loop::channels(size);
        let term = Term::new(Config::default(), &GridSize(size), listener.clone());
        let task = cx.spawn(async move |session, cx| {
            while let Ok(event) = events.recv().await {
                if session
                    .update(cx, |session, cx| session.handle_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            term: Arc::new(FairMutex::new(term)),
            handle,
            sink,
            size,
            pending: Some((options, listener, messages)),
            title: None,
            cwd: None,
            cwd_refresh: None,
            line: Line::Unknown,
            key,
            integrated: false,
            _events: task,
        }
    }

    /// Ajusta la grilla y el PTY. La primera llamada lanza el shell con el tamaño definitivo.
    pub fn set_size(&mut self, size: WindowSize) {
        let same = |a: WindowSize, b: WindowSize| {
            (a.num_cols, a.num_lines, a.cell_width, a.cell_height)
                == (b.num_cols, b.num_lines, b.cell_width, b.cell_height)
        };
        if self.pending.is_none() && same(self.size, size) {
            return;
        }
        self.size = size;
        self.term.lock().resize(GridSize(size));
        if let Some((options, listener, messages)) = self.pending.take() {
            pty_loop::spawn(options, size, self.term.clone(), listener, messages);
        }
        self.handle.send(Msg::Resize(size));
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.handle.send(Msg::Input(bytes.into()));
    }

    pub fn term(&self) -> &Arc<FairMutex<Term<Listener>>> {
        &self.term
    }

    /// Como `term`, para pintar: lo que llegue a partir de ahora provocará otro aviso.
    pub fn take_frame(&self) -> &Arc<FairMutex<Term<Listener>>> {
        self.sink.rearm();
        &self.term
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Último directorio conocido del programa en primer plano.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }

    /// Lo que se interrumpiría al cerrar: el programa en primer plano o la orden en curso.
    pub fn running(&self) -> Option<String> {
        let command = || (self.line == Line::Running).then(|| "una orden".to_owned());
        self.handle.program().or_else(command)
    }

    pub fn refresh_cwd(&mut self, cx: &mut Context<Self>) {
        let cwd = self.handle.cwd();
        // Con `sudo` o al arrancar no se puede consultar: vale el anterior.
        if cwd.is_some() && cwd != self.cwd {
            self.cwd = cwd;
            cx.emit(SessionEvent::CwdChanged);
        }
    }

    fn schedule_cwd_refresh(&mut self, cx: &mut Context<Self>) {
        if self.cwd_refresh.is_some() {
            return;
        }
        self.cwd_refresh = Some(cx.spawn(async move |session, cx| {
            cx.background_executor().timer(CWD_DELAY).await;
            // Falla solo si la sesión ya se ha cerrado.
            let _ = session.update(cx, |session, cx| {
                session.cwd_refresh = None;
                session.refresh_cwd(cx);
            });
        }));
    }

    /// Texto escrito hasta ahora, solo si el cursor está al final.
    pub fn input(&self) -> Option<String> {
        match &self.line {
            Line::Editing { text, at_end } => at_end.then(|| text.clone()),
            Line::Grid { line, column } => grid_input(&self.term.lock(), *line, *column),
            Line::Unknown | Line::Running => None,
        }
    }

    /// La entrada se lee de la grilla, así que cambia con cualquier salida.
    pub fn reads_grid(&self) -> bool {
        matches!(self.line, Line::Grid { .. })
    }

    fn handle_mark(
        &mut self,
        mark: OscMark,
        cursor: Point,
        history: usize,
        cx: &mut Context<Self>,
    ) {
        match mark {
            OscMark::Line { key, at_end, text } if key == self.key => {
                self.integrated = true;
                self.line = Line::Editing { text, at_end };
            }
            OscMark::Line { .. } => return,
            // Con zsh integrado, una marca B solo puede venir de otro shell, quizá remoto.
            OscMark::CommandStart if !self.integrated => {
                self.line = Line::Grid {
                    line: history as i64 + cursor.line.0 as i64,
                    column: cursor.column.0,
                };
            }
            OscMark::CommandStart => return,
            OscMark::OutputStart => {
                match &self.line {
                    Line::Editing { text, .. } => {
                        cx.emit(SessionEvent::CommandStarted(Some(text.clone())));
                    }
                    Line::Grid { .. } => cx.emit(SessionEvent::CommandStarted(None)),
                    Line::Unknown | Line::Running => {}
                }
                self.line = Line::Running;
            }
            OscMark::CommandEnd(code) => {
                if self.line == Line::Running {
                    cx.emit(SessionEvent::CommandEnded(code));
                }
                self.line = Line::Unknown;
            }
            OscMark::PromptStart => return self.refresh_cwd(cx),
            // El sistema es más fiable: esto solo cuenta si el proceso no se deja consultar.
            OscMark::Cwd(path) => {
                if self.handle.cwd().is_none() && self.cwd.as_ref() != Some(&path) {
                    self.cwd = Some(path);
                    cx.emit(SessionEvent::CwdChanged);
                }
                return;
            }
        }
        cx.emit(SessionEvent::LineChanged);
    }

    fn handle_event(&mut self, event: PtyEvent, cx: &mut Context<Self>) {
        match event {
            PtyEvent::Wakeup => {
                self.schedule_cwd_refresh(cx);
                cx.notify();
            }
            PtyEvent::Exited => cx.emit(SessionEvent::Exited),
            PtyEvent::Failed(message) => cx.emit(SessionEvent::Failed(message)),
            PtyEvent::Mark {
                mark,
                cursor,
                history,
            } => self.handle_mark(mark, cursor, history, cx),
            PtyEvent::Term(event) => match event {
                Event::Title(title) => {
                    self.title = Some(title);
                    cx.emit(SessionEvent::TitleChanged);
                }
                Event::ResetTitle => {
                    self.title = None;
                    cx.emit(SessionEvent::TitleChanged);
                }
                // OSC 52. Leer el portapapeles está desactivado en `Config`: cualquier
                // programa remoto podría pedirlo.
                Event::ClipboardStore(_, text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                Event::Bell => cx.emit(SessionEvent::Bell),
                _ => {}
            },
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.handle.send(Msg::Shutdown);
    }
}

/// El shell de inicio de sesión del usuario.
///
/// `integration` es la carpeta creada por `install_integration`. Sin directorio, o si ya no existe, empieza en la carpeta personal.
pub fn shell_options(cwd: Option<&Path>, integration: Option<&Path>) -> tty::Options {
    let mut variables = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "rust-term".to_owned()),
        (
            "TERM_PROGRAM_VERSION".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
        ),
    ]);
    // Las apps abiertas desde Finder no heredan el idioma y el shell rompería los acentos.
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .all(|name| env::var_os(name).is_none_or(|value| value.is_empty()))
    {
        variables.insert("LC_CTYPE".to_owned(), "UTF-8".to_owned());
    }
    let zsh = env::var_os("SHELL").is_some_and(|shell| Path::new(&shell).ends_with("zsh"));
    if let Some(folder) = integration.and_then(Path::to_str)
        && zsh
    {
        if let Ok(original) = env::var("ZDOTDIR") {
            variables.insert("RUST_TERM_ZDOTDIR".to_owned(), original);
        }
        variables.insert("ZDOTDIR".to_owned(), folder.to_owned());
    }
    let working_directory = cwd
        .filter(|path| path.is_dir())
        .map(Path::to_owned)
        .or_else(home);
    tty::Options {
        working_directory,
        env: variables,
        ..Default::default()
    }
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

/// Directorio desde el que se lanzó la app. Finder las arranca en `/`, que no dice nada.
pub fn launch_directory() -> Option<PathBuf> {
    env::current_dir()
        .ok()
        .filter(|path| path.parent().is_some())
}

/// Deja la integración de zsh en `folder`. Sin ella el terminal funciona igual, sin sugerencias.
pub fn install_integration(folder: PathBuf) -> Option<PathBuf> {
    const SCRIPT: &str = include_str!("../../assets/shell/zshenv.zsh");
    let path = folder.join(".zshenv");
    if fs::read_to_string(&path).is_ok_and(|text| text == SCRIPT) {
        return Some(folder);
    }
    let written = fs::create_dir_all(&folder).and_then(|()| fs::write(&path, SCRIPT));
    if let Err(error) = written {
        log::error!("no se pudo escribir {}: {error}", path.display());
        return None;
    }
    Some(folder)
}

/// `RandomState` toma su semilla del sistema.
fn random_key() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

/// Lee la entrada desde la marca hasta el cursor. Solo si cabe en una línea y no hay nada detrás.
fn grid_input<T>(term: &Term<T>, line: i64, column: usize) -> Option<String> {
    let cursor = term.grid().cursor.point;
    if term.history_size() as i64 + cursor.line.0 as i64 != line || cursor.column.0 < column {
        return None;
    }
    let row = &term.grid()[cursor.line];
    let blank = |column: usize| row[Column(column)].c == ' ';
    if !(cursor.column.0..term.columns()).all(blank) {
        return None;
    }
    let cells = (column..cursor.column.0).map(|column| &row[Column(column)]);
    Some(
        cells
            .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
            .map(|cell| cell.c)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{event::VoidListener, vte::ansi::Processor};

    use super::*;

    #[test]
    fn grid_input_reads_from_the_mark_to_the_cursor() {
        let size = WindowSize {
            num_lines: 3,
            num_cols: 20,
            cell_width: 1,
            cell_height: 1,
        };
        let mut term = Term::new(Config::default(), &GridSize(size), VoidListener);
        let mut parser: Processor = Processor::new();
        // Cuatro líneas en tres filas: hay una en el historial.
        parser.advance(&mut term, "a\r\nb\r\nc\r\n$ ls ñ".as_bytes());
        assert_eq!(grid_input(&term, 3, 2).as_deref(), Some("ls ñ"));
        assert_eq!(grid_input(&term, 2, 2), None);
        parser.advance(&mut term, b"\x1b[D");
        assert_eq!(grid_input(&term, 3, 2), None, "el cursor no está al final");
    }
}
