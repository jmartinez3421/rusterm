//! Hilo de E/S del PTY: lanza el shell, alimenta `Term` y vacía la cola de escritura.

use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::File,
    io::{self, ErrorKind, Read, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use alacritty_terminal::{
    event::{Event, EventListener, OnResize, WindowSize},
    grid::Dimensions,
    index::Point,
    sync::FairMutex,
    term::Term,
    tty::{self, ChildEvent, EventedPty, EventedReadWrite, Pty},
    vte::ansi::Processor,
};
use polling::{Event as Interest, Events, PollMode, Poller};

use super::{
    commands::Marker,
    osc::{OscMark, OscScanner},
    process,
};
use crate::theme;

// Claves con las que `tty::Pty` se registra en el `Poller`.
const PTY_KEY: usize = 0;
const CHILD_KEY: usize = 1;

/// Máximo leído antes de volver a atender la entrada del usuario.
const READ_BUDGET: usize = 64 * 1024;

/// Lecturas como máximo para recoger lo que quede cuando el shell termina.
const FINAL_READS: usize = 64;

pub enum Msg {
    Input(Cow<'static, [u8]>),
    Resize(WindowSize),
    Shutdown,
}

pub enum PtyEvent {
    /// Hay contenido nuevo. Nunca hay más de uno pendiente.
    Wakeup,
    Term(Event),
    Mark {
        mark: OscMark,
        cursor: Point,
        /// Líneas de historial en ese momento: con ellas `cursor` sigue valiendo tras un scroll.
        history: usize,
    },
    Exited,
    Failed(String),
}

/// Envía mensajes al hilo del PTY desde cualquier otro hilo.
#[derive(Clone)]
pub struct PtyHandle {
    tx: mpsc::Sender<Msg>,
    poller: Arc<OnceLock<Arc<Poller>>>,
    /// Lo mantiene abierto el hilo: al terminar, deja de estar disponible.
    pty: Arc<OnceLock<Weak<File>>>,
}

impl PtyHandle {
    pub fn send(&self, msg: Msg) {
        // Si el hilo ya terminó no hay nadie a quien escribir.
        if self.tx.send(msg).is_ok()
            && let Some(poller) = self.poller.get()
            && let Err(error) = poller.notify()
        {
            log::error!("no se pudo despertar al hilo del PTY: {error}");
        }
    }

    /// Directorio del programa en primer plano, si se puede consultar.
    pub fn cwd(&self) -> Option<PathBuf> {
        process::foreground_cwd(&*self.pty.get()?.upgrade()?)
    }

    /// Programa en primer plano, si no es un shell.
    pub fn program(&self) -> Option<String> {
        process::foreground_program(&*self.pty.get()?.upgrade()?)
    }
}

/// Avisos hacia la interfaz, con los `Wakeup` agrupados.
#[derive(Clone)]
pub struct EventSink {
    tx: async_channel::Sender<PtyEvent>,
    wakeup_pending: Arc<AtomicBool>,
}

impl EventSink {
    fn send(&self, event: PtyEvent) {
        // Solo falla si la interfaz ya cerró la sesión.
        let _ = self.tx.try_send(event);
    }

    fn wake(&self) {
        if !self.wakeup_pending.swap(true, Ordering::AcqRel) {
            self.send(PtyEvent::Wakeup);
        }
    }

    /// Permite el siguiente `Wakeup`. Hay que llamarla antes de bloquear `Term` para leerlo.
    pub fn rearm(&self) {
        self.wakeup_pending.store(false, Ordering::Release);
    }
}

/// Recibe los eventos de `Term`. Contesta aquí mismo las consultas de los programas para que
/// las respuestas salgan en el orden en que se pidieron.
#[derive(Clone)]
pub struct Listener {
    handle: PtyHandle,
    sink: EventSink,
    size: Arc<Mutex<WindowSize>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let reply = match event {
            Event::PtyWrite(text) => text,
            Event::ColorRequest(index, format) => format(theme::palette(index)),
            Event::TextAreaSizeRequest(format) => {
                format(*self.size.lock().unwrap_or_else(PoisonError::into_inner))
            }
            Event::Wakeup => return self.sink.wake(),
            event => return self.sink.send(PtyEvent::Term(event)),
        };
        self.handle.send(Msg::Input(Cow::Owned(reply.into_bytes())));
    }
}

/// Extremos de los canales, creados antes de lanzar el hilo.
pub struct Channels {
    pub handle: PtyHandle,
    pub sink: EventSink,
    pub listener: Listener,
    pub messages: mpsc::Receiver<Msg>,
    pub events: async_channel::Receiver<PtyEvent>,
}

pub fn channels(size: WindowSize) -> Channels {
    let (tx, messages) = mpsc::channel();
    let (event_tx, events) = async_channel::unbounded();
    let handle = PtyHandle {
        tx,
        poller: Arc::default(),
        pty: Arc::default(),
    };
    let sink = EventSink {
        tx: event_tx,
        wakeup_pending: Arc::default(),
    };
    let listener = Listener {
        handle: handle.clone(),
        sink: sink.clone(),
        size: Arc::new(Mutex::new(size)),
    };
    Channels {
        handle,
        sink,
        listener,
        messages,
        events,
    }
}

/// Lanza el shell y su bucle en un hilo propio. Los fallos llegan como `PtyEvent::Failed`.
pub fn spawn(
    options: tty::Options,
    size: WindowSize,
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    messages: mpsc::Receiver<Msg>,
) {
    let sink = listener.sink.clone();
    let spawned = thread::Builder::new().name("pty".into()).spawn(move || {
        let sink = listener.sink.clone();
        match PtyLoop::start(&options, size, term, listener, messages) {
            Ok(pty_loop) => pty_loop.run(),
            Err(error) => sink.send(PtyEvent::Failed(error.to_string())),
        }
    });
    if let Err(error) = spawned {
        sink.send(PtyEvent::Failed(error.to_string()));
    }
}

/// macOS deja escapar a veces este código interno del kernel (`EREDRIVEOPEN`, «vuelve a abrir») si
/// se abren varios PTY a la vez. Ocurre antes de crear el proceso, así que se puede repetir.
const REDRIVE_OPEN: i32 = -6;
const OPEN_ATTEMPTS: usize = 10;

fn open_pty<T>(mut open: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..OPEN_ATTEMPTS {
        match open() {
            Err(error) if error.raw_os_error() == Some(REDRIVE_OPEN) => {
                thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
    open()
}

struct PtyLoop {
    pty: Pty,
    /// Copia del descriptor que `PtyHandle` consulta desde otros hilos.
    _shared: Arc<File>,
    poller: Arc<Poller>,
    interest: Interest,
    messages: mpsc::Receiver<Msg>,
    listener: Listener,
    term: Arc<FairMutex<Term<Listener>>>,
    parser: Processor,
    scanner: OscScanner,
    marker: Marker,
    buffer: Box<[u8]>,
    writes: VecDeque<Cow<'static, [u8]>>,
    /// Bytes ya escritos del primer elemento de `writes`.
    written: usize,
}

impl PtyLoop {
    fn start(
        options: &tty::Options,
        size: WindowSize,
        term: Arc<FairMutex<Term<Listener>>>,
        listener: Listener,
        messages: mpsc::Receiver<Msg>,
    ) -> io::Result<Self> {
        let mut pty = open_pty(|| process::spawn_alone(|| tty::new(options, size, 0)))?;
        let poller = Arc::new(Poller::new()?);
        let interest = Interest::readable(PTY_KEY);
        // SAFETY: `run` da de baja el PTY antes de que `self` se destruya.
        unsafe { pty.register(&poller, interest, PollMode::Level)? };
        let shared = Arc::new(pty.file().try_clone()?);
        let _ = listener.handle.pty.set(Arc::downgrade(&shared));
        // A partir de aquí `send` despierta al hilo; lo encolado antes se lee al empezar.
        let _ = listener.handle.poller.set(poller.clone());
        Ok(Self {
            pty,
            _shared: shared,
            poller,
            interest,
            messages,
            listener,
            term,
            parser: Processor::new(),
            scanner: OscScanner::default(),
            marker: Marker::default(),
            buffer: vec![0; READ_BUDGET].into_boxed_slice(),
            writes: VecDeque::new(),
            written: 0,
        })
    }

    fn run(mut self) {
        match self.run_until_exit() {
            Ok(()) => {}
            Err(error) => log::error!("error en el bucle del PTY: {error}"),
        }
        if let Err(error) = self.pty.deregister(&self.poller) {
            log::warn!("no se pudo dar de baja el PTY: {error}");
        }
        self.listener.sink.send(PtyEvent::Exited);
    }

    fn run_until_exit(&mut self) -> io::Result<()> {
        let mut events = Events::new();
        loop {
            if !self.drain_messages() {
                return Ok(());
            }
            self.write()?;
            self.update_interest(self.interest.readable)?;

            let sync_deadline = self.parser.sync_timeout().sync_timeout();
            let timeout =
                sync_deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            events.clear();
            match self.poller.wait(&mut events, timeout) {
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                result => result?,
            };

            // El programa abrió una actualización sincronizada y no la cerró a tiempo.
            if sync_deadline.is_some_and(|deadline| deadline <= Instant::now()) {
                self.parser.stop_sync(&mut *self.term.lock());
                self.listener.sink.wake();
            }

            for event in events.iter() {
                if event.key == PTY_KEY && event.readable {
                    self.read()?;
                } else if event.key == CHILD_KEY
                    && let Some(ChildEvent::Exited(_)) = self.pty.next_child_event()
                {
                    // Con tope: un proceso en segundo plano puede seguir escribiendo.
                    for _ in 0..FINAL_READS {
                        if self.read()? == 0 {
                            break;
                        }
                    }
                    return Ok(());
                }
            }
        }
    }

    /// Devuelve `false` cuando hay que terminar.
    fn drain_messages(&mut self) -> bool {
        loop {
            match self.messages.try_recv() {
                Ok(Msg::Input(bytes)) if bytes.is_empty() => {}
                Ok(Msg::Input(bytes)) => self.writes.push_back(bytes),
                Ok(Msg::Resize(size)) => {
                    *self
                        .listener
                        .size
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = size;
                    self.pty.on_resize(size);
                }
                Ok(Msg::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => return false,
                Err(mpsc::TryRecvError::Empty) => return true,
            }
        }
    }

    /// Lee lo disponible hasta `READ_BUDGET` y lo procesa con un solo bloqueo de `Term`.
    fn read(&mut self) -> io::Result<usize> {
        let mut len = 0;
        while len < self.buffer.len() {
            match self.pty.reader().read(&mut self.buffer[len..]) {
                Ok(0) => {
                    self.update_interest(false)?;
                    break;
                }
                Ok(count) => len += count,
                Err(error) => match error.kind() {
                    ErrorKind::Interrupted => {}
                    ErrorKind::WouldBlock => break,
                    // Linux avisa así de que el otro extremo se ha cerrado.
                    _ if error.raw_os_error() == Some(libc::EIO) => {
                        self.update_interest(false)?;
                        break;
                    }
                    _ => return Err(error),
                },
            }
        }
        if len > 0 {
            self.process(len);
        }
        Ok(len)
    }

    fn process(&mut self, len: usize) {
        let mut rest = &self.buffer[..len];
        let mut marks = Vec::new();
        {
            let mut term = self.term.lock();
            while let Some((consumed, mark)) = self.scanner.next_mark(rest) {
                self.parser.advance(&mut *term, &rest[..consumed]);
                self.marker.mark(&mut term, &mark);
                marks.push(PtyEvent::Mark {
                    mark,
                    cursor: term.grid().cursor.point,
                    history: term.history_size(),
                });
                rest = &rest[consumed..];
            }
            self.parser.advance(&mut *term, rest);
        }
        for mark in marks {
            self.listener.sink.send(mark);
        }
        // Dentro de una actualización sincronizada no hay nada nuevo que pintar.
        if self.parser.sync_bytes_count() < len {
            self.listener.sink.wake();
        }
    }

    fn write(&mut self) -> io::Result<()> {
        while let Some(bytes) = self.writes.front() {
            match self.pty.writer().write(&bytes[self.written..]) {
                Ok(0) => break,
                Ok(count) => {
                    self.written += count;
                    if self.written == bytes.len() {
                        self.writes.pop_front();
                        self.written = 0;
                    }
                }
                Err(error) => match error.kind() {
                    ErrorKind::Interrupted => {}
                    ErrorKind::WouldBlock => break,
                    _ if error.raw_os_error() == Some(libc::EIO) => {
                        self.writes.clear();
                        self.written = 0;
                    }
                    _ => return Err(error),
                },
            }
        }
        Ok(())
    }

    fn update_interest(&mut self, readable: bool) -> io::Result<()> {
        let interest = Interest::new(PTY_KEY, readable, !self.writes.is_empty());
        if interest != self.interest {
            self.pty
                .reregister(&self.poller, interest, PollMode::Level)?;
            self.interest = interest;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use alacritty_terminal::{
        index::{Column, Line},
        term::{Config, test::TermSize},
    };

    use super::*;

    const SIZE: WindowSize = WindowSize {
        num_lines: 10,
        num_cols: 40,
        cell_width: 8,
        cell_height: 16,
    };

    struct Session {
        term: Arc<FairMutex<Term<Listener>>>,
        handle: PtyHandle,
        sink: EventSink,
        events: async_channel::Receiver<PtyEvent>,
    }

    impl Session {
        fn run(program: &str, args: &[&str]) -> Self {
            let Channels {
                handle,
                sink,
                listener,
                messages,
                events,
            } = channels(SIZE);
            let term = Arc::new(FairMutex::new(Term::new(
                Config::default(),
                &TermSize::new(SIZE.num_cols as usize, SIZE.num_lines as usize),
                listener.clone(),
            )));
            let options = tty::Options {
                shell: Some(tty::Shell::new(
                    program.into(),
                    args.iter().map(|arg| arg.to_string()).collect(),
                )),
                env: HashMap::from([("TERM".into(), "xterm-256color".into())]),
                ..Default::default()
            };
            spawn(options, SIZE, term.clone(), listener, messages);
            Self {
                term,
                handle,
                sink,
                events,
            }
        }

        fn shell(script: &str) -> Self {
            Self::run("/bin/sh", &["-c", script])
        }

        fn input(&self, bytes: &'static [u8]) {
            self.handle.send(Msg::Input(Cow::Borrowed(bytes)));
        }

        fn text(&self) -> String {
            let term = self.term.lock();
            let end = Point::new(term.bottommost_line(), term.last_column());
            term.bounds_to_string(Point::new(Line(0), Column(0)), end)
        }

        #[track_caller]
        fn wait_until(&self, what: &str, mut done: impl FnMut(&Self) -> bool) {
            let start = Instant::now();
            while !done(self) {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "sin respuesta: {what}. Pantalla: {:?}",
                    self.text()
                );
                thread::sleep(Duration::from_millis(5));
            }
        }

        /// Espera al final y devuelve los eventos recibidos por el camino.
        #[track_caller]
        fn wait_for_exit(&self) -> Vec<PtyEvent> {
            let mut events = Vec::new();
            self.wait_until("fin del proceso", |session| {
                while let Ok(event) = session.events.try_recv() {
                    events.push(event);
                }
                matches!(events.last(), Some(PtyEvent::Exited | PtyEvent::Failed(_)))
            });
            events
        }
    }

    #[test]
    fn output_reaches_the_grid_before_exit() {
        let session = Session::shell("printf hola");
        let events = session.wait_for_exit();
        assert!(matches!(events.last(), Some(PtyEvent::Exited)));
        assert_eq!(session.text().trim_end(), "hola");
    }

    #[test]
    fn input_reaches_the_program() {
        let session = Session::shell("read -r line; printf \"<$line>\"");
        session.input(b"buenas\r");
        session.wait_for_exit();
        assert!(session.text().contains("<buenas>"));
    }

    #[test]
    fn resize_reaches_the_program() {
        let session = Session::shell("read -r _; stty size");
        session.handle.send(Msg::Resize(WindowSize {
            num_lines: 7,
            num_cols: 33,
            ..SIZE
        }));
        session.input(b"\r");
        session.wait_for_exit();
        assert!(session.text().contains("7 33"), "{:?}", session.text());
    }

    #[test]
    fn flood_can_be_interrupted_and_coalesces_wakeups() {
        let session = Session::shell("yes");
        session.wait_until("salida de yes", |session| session.text().contains('y'));
        thread::sleep(Duration::from_millis(200));
        session.input(b"\x03");
        let events = session.wait_for_exit();
        let wakeups = events
            .iter()
            .filter(|event| matches!(event, PtyEvent::Wakeup))
            .count();
        assert_eq!(wakeups, 1);
    }

    #[test]
    fn rearming_allows_the_next_wakeup() {
        let session = Session::shell("cat");
        session.input(b"uno\r");
        session.wait_until("eco", |session| session.text().contains("uno"));
        while session.events.try_recv().is_ok() {}
        session.sink.rearm();
        session.input(b"dos\r");
        session.wait_until("segundo aviso", |session| {
            matches!(session.events.try_recv(), Ok(PtyEvent::Wakeup))
        });
        session.handle.send(Msg::Shutdown);
        session.wait_for_exit();
    }

    #[test]
    fn opening_is_retried_only_for_the_transient_error() {
        let mut calls = 0;
        let mut fail = |code: i32, times: usize| {
            calls = 0;
            let result = open_pty(|| {
                calls += 1;
                if calls <= times {
                    Err(io::Error::from_raw_os_error(code))
                } else {
                    Ok(())
                }
            });
            (result.is_ok(), calls)
        };
        assert_eq!(fail(REDRIVE_OPEN, 2), (true, 3));
        assert_eq!(fail(REDRIVE_OPEN, 99), (false, OPEN_ATTEMPTS));
        assert_eq!(fail(libc::ENOENT, 2), (false, 1));
    }

    #[test]
    fn only_programs_that_are_not_shells_count_as_running() {
        let busy = Session::run("/bin/cat", &[]);
        busy.wait_until("cat en marcha", |session| {
            session.handle.program().as_deref() == Some("cat")
        });
        let idle = Session::shell("echo listo; read -r _");
        idle.wait_until("shell", |session| session.text().contains("listo"));
        assert_eq!(idle.handle.program(), None);
    }

    #[test]
    fn terminals_opened_at_the_same_instant_all_start() {
        for _ in 0..8 {
            // Siguen todas abiertas mientras se comprueba: la que se quedara esperando a otra no
            // arrancaría nunca.
            let sessions: Vec<Session> =
                (0..12).map(|_| Session::shell("echo listo; cat")).collect();
            for session in &sessions {
                session.wait_until("arranque", |session| session.text().contains("listo"));
            }
            for session in &sessions {
                session.handle.send(Msg::Shutdown);
            }
        }
    }

    #[test]
    fn missing_shell_is_reported() {
        let session = Session::run("/no/existe", &[]);
        let events = session.wait_for_exit();
        assert!(matches!(
            events.last(),
            Some(PtyEvent::Failed(message)) if message.contains("/no/existe")
        ));
    }

    #[test]
    fn marks_carry_the_cursor_position_at_that_instant() {
        let session = Session::shell(r"printf 'ab\033]133;B\007cd'");
        let events = session.wait_for_exit();
        let cursor = events.iter().find_map(|event| match event {
            PtyEvent::Mark {
                mark: OscMark::CommandStart,
                cursor,
                ..
            } => Some(*cursor),
            _ => None,
        });
        assert_eq!(cursor, Some(Point::new(Line(0), Column(2))));
    }

    #[test]
    fn working_directory_follows_the_foreground_program() {
        let session = Session::shell("cd /usr/lib; echo listo; read -r _");
        session.wait_until("directorio", |session| {
            session.text().contains("listo") && session.handle.cwd() == Some("/usr/lib".into())
        });
        session.input(b"\r");
        session.wait_for_exit();
        session.wait_until("descriptor cerrado", |session| {
            session.handle.cwd().is_none()
        });
    }

    #[test]
    fn terminal_queries_are_answered_in_order() {
        // OSC 11 seguido de DA1: los programas usan la segunda respuesta como fin de espera.
        let session = Session::shell(
            r"stty raw -echo; printf '\033]11;?\007\033[c'; dd bs=1 count=29 2>/dev/null | od -c",
        );
        session.wait_for_exit();
        let text = session.text().replace([' ', '\n'], "");
        let color = text.find("]11;rgb:").expect("falta el color");
        let attributes = text.find("[?").expect("faltan los atributos");
        assert!(color < attributes, "{text}");
    }
}
