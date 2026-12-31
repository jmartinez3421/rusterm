//! Sesión de terminal: `Term`, su PTY y el ciclo de vida del shell.

use std::{
    borrow::Cow,
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use alacritty_terminal::{
    event::{Event, WindowSize},
    grid::Dimensions,
    sync::FairMutex,
    term::{Config, Term},
    tty,
};
use gpui::{ClipboardItem, Context, EventEmitter, Task};

use super::pty_loop::{self, Channels, EventSink, Listener, Msg, PtyEvent, PtyHandle};

pub enum SessionEvent {
    Exited,
    Failed(String),
    TitleChanged,
    CwdChanged,
    Bell,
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
    _events: Task<()>,
}

impl EventEmitter<SessionEvent> for PtySession {}

impl PtySession {
    pub fn new(options: tty::Options, cx: &mut Context<Self>) -> Self {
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

    fn handle_event(&mut self, event: PtyEvent, cx: &mut Context<Self>) {
        match event {
            PtyEvent::Wakeup => {
                self.schedule_cwd_refresh(cx);
                cx.notify();
            }
            PtyEvent::Exited => cx.emit(SessionEvent::Exited),
            PtyEvent::Failed(message) => cx.emit(SessionEvent::Failed(message)),
            // El directorio y el autocompletado (Fase 3) partirán de estas marcas.
            PtyEvent::Mark { mark, cursor } => log::trace!("{mark:?} en {cursor:?}"),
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
/// Sin directorio, o si ya no existe, empieza en la carpeta personal.
pub fn shell_options(cwd: Option<&Path>) -> tty::Options {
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
