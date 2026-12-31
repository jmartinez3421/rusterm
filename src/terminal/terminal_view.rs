//! Vista del terminal: foco, teclado, ratón, portapapeles e IME.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use alacritty_terminal::{
    event::WindowSize,
    grid::{Dimensions, Scroll},
    index::{Column, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, viewport_to_point},
    tty,
};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Div, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, Modifiers,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, PromptLevel, Render, ScrollEvent, Size, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Task, TouchPhase, UTF16Selection, Window,
    div, px,
};

use super::{
    commands::{commands, nth_command, output, step, sticky},
    input::{self, Mods, ScrollAction},
    pty_session::{PtySession, SessionEvent},
    search::{Match, Searcher},
    terminal_element::TerminalElement,
};
use crate::{
    app::{
        Copy, CopyOutput, Find, FindNewer, FindOlder, NextCommand, Paste, PreviousCommand,
        SelectAll,
    },
    autocomplete::{Autocomplete, Candidates, Engine},
    config::Config,
    links::{Link, Probe, Target, editor},
    sidebar::icon,
    text_field::{FieldEvent, TextField},
    theme,
};

/// Espacio a los lados de la grilla.
pub(super) const MARGIN: Pixels = px(10.);

/// Geometría de la grilla en la ventana.
#[derive(Clone, Copy, Debug)]
pub struct GridLayout {
    pub bounds: Bounds<Pixels>,
    pub cell: Size<Pixels>,
    pub cols: usize,
    pub lines: usize,
}

impl GridLayout {
    pub fn new(bounds: Bounds<Pixels>, cell: Size<Pixels>) -> Self {
        // `Term` necesita al menos dos columnas para los caracteres anchos.
        let fit = |space: Pixels, step: Pixels, min: usize| {
            ((space / step).floor().max(0.) as usize).clamp(min, u16::MAX as usize)
        };
        Self {
            bounds,
            cell,
            cols: fit(bounds.size.width, cell.width, 2),
            lines: fit(bounds.size.height, cell.height, 1),
        }
    }

    pub fn window_size(&self) -> WindowSize {
        WindowSize {
            num_lines: self.lines as u16,
            num_cols: self.cols as u16,
            cell_width: self.cell.width.as_f32().round() as u16,
            cell_height: self.cell.height.as_f32().round() as u16,
        }
    }

    /// Celda visible bajo una posición, limitada a la grilla, y la mitad en la que cae.
    fn cell_at(&self, position: Point<Pixels>) -> (GridPoint<usize>, Side) {
        let x = (position.x - self.bounds.left()) / self.cell.width;
        let y = (position.y - self.bounds.top()) / self.cell.height;
        let line = (y.max(0.) as usize).min(self.lines - 1);
        let col = (x.max(0.) as usize).min(self.cols - 1);
        let side = if x - col as f32 > 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        (GridPoint::new(line, Column(col)), side)
    }
}

pub enum TerminalEvent {
    Exited,
    LabelChanged,
    /// Se ha pulsado con el ratón.
    Pressed,
    CommandStarted,
    CommandEnded {
        command: String,
        code: Option<i32>,
        elapsed: Duration,
    },
    /// Abrir otra terminal con esta orden.
    Run(String),
}

/// Búsqueda abierta sobre la terminal.
struct Search {
    field: Entity<TextField>,
    matches: Vec<Match>,
    current: Option<usize>,
    task: Option<Task<()>>,
    refresh: Option<Task<()>>,
    _events: Subscription,
}

/// Espera antes de repetir una búsqueda por la salida nueva.
const SEARCH_DELAY: Duration = Duration::from_millis(150);

/// Texto gris a la derecha del cursor y lo necesario para calcularlo.
#[derive(Default)]
struct Suggestion {
    input: Option<String>,
    /// Última orden ejecutada y dónde.
    executed: Option<(String, PathBuf)>,
    rest: Option<String>,
    /// Se está viendo: solo entonces se puede aceptar o descartar.
    visible: bool,
    /// Descartada con Esc hasta que cambie la línea.
    dismissed: bool,
    candidates: Arc<Candidates>,
    scan: Option<Task<()>>,
}

pub struct TerminalView {
    session: Entity<PtySession>,
    focus: FocusHandle,
    pub(super) layout: Option<GridLayout>,
    /// Celda del cursor en la ventana, donde el IME coloca sus candidatos.
    pub(super) cursor_bounds: Option<Bounds<Pixels>>,
    /// Texto a medio componer: teclas muertas e IME.
    composing: String,
    selecting: bool,
    /// Botón que un programa está siguiendo con el modo ratón.
    reported_button: Option<u8>,
    reported_cell: Option<GridPoint<usize>>,
    /// Desplazamiento del trackpad que aún no llega a una línea.
    scroll_remainder: Pixels,
    error: Option<String>,
    suggestion: Suggestion,
    command_started: Option<Instant>,
    /// Lo que se abriría con Cmd+clic, ya comprobado.
    link: Option<Link>,
    /// Posición del puntero mientras se mantiene Cmd.
    link_position: Option<Point<Pixels>>,
    link_task: Option<Task<()>>,
    search: Option<Search>,
    /// Orden elegida, contando desde la última: así sigue siendo la misma aunque se recorte el
    /// historial.
    selected_command: Option<usize>,
    /// Se ha ejecutado alguna orden, así que hay entre qué moverse.
    has_commands: bool,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub fn new(options: tty::Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = cx.new(|cx| PtySession::new(options, cx));
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.observe(&session, |view, session, cx| {
                // El contenido puede haberse movido bajo el puntero.
                if let Some(position) = view.link_position {
                    view.check_link(position, cx);
                }
                view.refresh_search(cx);
                if session.read(cx).reads_grid() {
                    view.update_input(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&session, window, Self::on_session_event),
            cx.observe_window_activation(window, |view, window, cx| {
                if view.mode(cx).contains(TermMode::FOCUS_IN_OUT) {
                    let report: &[u8] = if window.is_window_active() {
                        b"\x1b[I"
                    } else {
                        b"\x1b[O"
                    };
                    view.session.read(cx).write(report);
                }
                cx.notify();
            }),
        ];
        Self {
            session,
            focus,
            layout: None,
            cursor_bounds: None,
            composing: String::new(),
            selecting: false,
            reported_button: None,
            reported_cell: None,
            scroll_remainder: px(0.),
            error: None,
            suggestion: Suggestion::default(),
            command_started: None,
            link: None,
            link_position: None,
            link_task: None,
            search: None,
            selected_command: None,
            has_commands: false,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn session(&self) -> &Entity<PtySession> {
        &self.session
    }

    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub(super) fn composing(&self) -> &str {
        &self.composing
    }

    pub fn cwd(&self, cx: &App) -> Option<PathBuf> {
        Some(self.session.read(cx).cwd()?.to_owned())
    }

    /// Título puesto por el programa o, si no hay, el nombre de la carpeta.
    pub fn label(&self, cx: &App) -> Option<String> {
        let session = self.session.read(cx);
        if let Some(title) = session.title().filter(|title| !title.trim().is_empty()) {
            return Some(title.to_owned());
        }
        session.cwd().map(folder_name)
    }

    /// Lo que se interrumpiría al cerrarla.
    pub fn running(&self, cx: &App) -> Option<String> {
        self.session.read(cx).running()
    }

    /// Escribe una orden como si la tecleara el usuario.
    pub fn run(&self, command: &str, cx: &App) {
        self.session
            .read(cx)
            .write(format!("{command}\r").into_bytes());
    }

    /// Sitio que ocupa la grilla, para los tests.
    #[cfg(test)]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.layout.map(|layout| layout.bounds).unwrap_or_default()
    }

    /// Texto de la pantalla, para los tests.
    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        let term = self.session.read(cx).term().lock();
        let offset = term.grid().display_offset();
        let last = GridPoint::new(term.screen_lines() - 1, term.last_column());
        term.bounds_to_string(
            viewport_to_point(offset, GridPoint::new(0, Column(0))),
            viewport_to_point(offset, last),
        )
    }

    /// Una terminal oculta no se entera de los cambios de directorio hasta volver a verse.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.refresh_cwd(cx));
    }

    fn on_session_event(
        &mut self,
        _: &Entity<PtySession>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::Exited => cx.emit(TerminalEvent::Exited),
            SessionEvent::Failed(message) => {
                self.error = Some(format!("No se pudo abrir el shell: {message}"));
                cx.notify();
            }
            SessionEvent::TitleChanged => cx.emit(TerminalEvent::LabelChanged),
            SessionEvent::CwdChanged => {
                cx.emit(TerminalEvent::LabelChanged);
                self.scan(cx);
            }
            SessionEvent::LineChanged => self.update_input(cx),
            SessionEvent::CommandStarted(command) => {
                self.selected_command = None;
                self.has_commands = true;
                self.command_started = Some(cx.background_executor().now());
                cx.emit(TerminalEvent::CommandStarted);
                let command = command.clone().or_else(|| self.suggestion.input.clone());
                self.suggestion.executed = command.zip(self.cwd(cx));
                if let Some((engine, (command, cwd))) =
                    Self::engine(cx).zip(self.suggestion.executed.as_ref())
                {
                    engine.record(cwd, command);
                }
            }
            SessionEvent::CommandEnded(code) => {
                let executed = self.suggestion.executed.take();
                // 127: el shell no ha encontrado la orden.
                if *code == Some(127)
                    && let Some((engine, (command, cwd))) = Self::engine(cx).zip(executed.as_ref())
                {
                    engine.forget(cwd, command);
                }
                if let Some(started) = self.command_started.take() {
                    let elapsed = cx.background_executor().now() - started;
                    cx.emit(TerminalEvent::CommandEnded {
                        command: executed.map(|(command, _)| command).unwrap_or_default(),
                        code: *code,
                        elapsed,
                    });
                }
            }
            SessionEvent::Bell => window.play_system_bell(),
        }
    }

    fn engine(cx: &App) -> Option<Arc<Engine>> {
        Some(cx.try_global::<Autocomplete>()?.0.clone())
    }

    fn update_input(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.session.read(cx).input() else {
            // Se conserva `input`: sin integración es la orden que se registrará al ejecutar.
            self.suggestion.rest = None;
            return cx.notify();
        };
        let previous = self.suggestion.input.replace(input);
        let current = self.suggestion.input.as_deref().unwrap_or_default();
        if previous.as_deref() != Some(current) {
            self.suggestion.dismissed = false;
            // Al empezar una línea se comprueba si el proyecto ha cambiado.
            if previous.is_none_or(|previous| previous.is_empty()) && !current.is_empty() {
                self.scan(cx);
            }
        }
        self.update_suggestion(cx);
    }

    fn update_suggestion(&mut self, cx: &mut Context<Self>) {
        let suggestion = &self.suggestion;
        self.suggestion.rest = if suggestion.dismissed || self.session.read(cx).input().is_none() {
            None
        } else {
            Self::engine(cx)
                .zip(self.cwd(cx))
                .and_then(|(engine, cwd)| {
                    engine.suggest(&cwd, suggestion.input.as_deref()?, &suggestion.candidates)
                })
        };
        cx.notify();
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        let Some((engine, cwd)) = Self::engine(cx).zip(self.cwd(cx)) else {
            return;
        };
        let scan = cx.background_spawn(async move { engine.scan(&cwd) });
        self.suggestion.scan = Some(cx.spawn(async move |view, cx| {
            let candidates = scan.await;
            // Falla solo si la terminal ya se ha cerrado.
            let _ = view.update(cx, |view, cx| {
                if !Arc::ptr_eq(&view.suggestion.candidates, &candidates) {
                    let icon = view.project_icon();
                    view.suggestion.candidates = candidates;
                    view.update_suggestion(cx);
                    if icon != view.project_icon() {
                        cx.emit(TerminalEvent::LabelChanged);
                    }
                }
            });
        }));
    }

    pub(super) fn suggestion(&self) -> Option<&str> {
        self.suggestion.rest.as_deref()
    }

    pub(super) fn set_suggestion_visible(&mut self, visible: bool) {
        self.suggestion.visible = visible;
    }

    /// Acepta o descarta la sugerencia. Devuelve `false` si la tecla no es para ella.
    fn suggestion_key(&mut self, key: &str, mods: Mods, cx: &mut Context<Self>) -> bool {
        if !self.suggestion.visible {
            return false;
        }
        let Some(rest) = &self.suggestion.rest else {
            return false;
        };
        let only_alt = Mods {
            alt: true,
            ..Default::default()
        };
        let accepted = match key {
            "right" if mods == Mods::default() => rest.clone(),
            "right" if mods == only_alt => next_word(rest).to_owned(),
            "escape" if mods == Mods::default() => {
                self.suggestion.dismissed = true;
                self.update_suggestion(cx);
                return true;
            }
            _ => return false,
        };
        // La siguiente llegará cuando el shell confirme la línea nueva.
        self.suggestion.rest = None;
        self.type_bytes(accepted.into_bytes(), cx);
        true
    }

    pub(super) fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }

    fn clear_link(&mut self, cx: &mut Context<Self>) {
        self.link_position = None;
        self.link_task = None;
        if self.link.take().is_some() {
            cx.notify();
        }
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.platform {
            self.find_link(window.mouse_position(), cx);
        } else {
            self.clear_link(cx);
        }
    }

    /// Celda del historial bajo una posición de la ventana, si cae dentro de la grilla.
    fn grid_point(&self, position: Point<Pixels>, cx: &App) -> Option<GridPoint> {
        let layout = self.layout?;
        if !layout.bounds.contains(&position) {
            return None;
        }
        let (cell, _) = layout.cell_at(position);
        let term = self.session.read(cx).term().lock();
        Some(viewport_to_point(term.grid().display_offset(), cell))
    }

    /// Busca en segundo plano algo que abrir bajo el puntero.
    fn probe(&self, point: GridPoint, cx: &Context<Self>) -> Option<Task<Option<Link>>> {
        let probe = Probe::new(&self.session.read(cx).term().lock(), point)?;
        let cwd = self.cwd(cx);
        Some(cx.background_spawn(async move { probe.resolve(cwd.as_deref()) }))
    }

    fn find_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.link_position = Some(position);
        let point = self.grid_point(position, cx);
        let link = self.link.as_ref().zip(point);
        if !link.is_some_and(|(link, point)| link.contains(point)) {
            self.check_link(position, cx);
        }
    }

    /// Lo subrayado se mantiene hasta tener la respuesta: así no parpadea con cada salida.
    fn check_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let point = self.grid_point(position, cx);
        let probe = point.and_then(|point| self.probe(point, cx));
        self.link_task = Some(cx.spawn(async move |view, cx| {
            let link = match probe {
                Some(probe) => probe.await,
                None => None,
            };
            // Falla solo si la terminal ya se ha cerrado.
            let _ = view.update(cx, |view, cx| {
                if view.link != link {
                    view.link = link;
                    cx.notify();
                }
            });
        }));
    }

    /// Abre lo que haya bajo el puntero. No depende de que ya esté subrayado.
    fn open_link(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let probe = self
            .grid_point(position, cx)
            .and_then(|point| self.probe(point, cx));
        let Some(probe) = probe else { return };
        let editor = Config::get(cx).editor;
        cx.spawn_in(window, async move |view, cx| {
            let location = match probe.await.map(|link| link.target) {
                None => return,
                Some(Target::Url(url)) => {
                    let _ = cx.update(|_, cx| cx.open_url(&url));
                    return;
                }
                Some(Target::File(location)) => location,
            };
            if let Some(command) = editor::terminal_command(editor.as_deref(), &location) {
                let _ = view.update(cx, |_, cx| cx.emit(TerminalEvent::Run(command)));
                return;
            }
            let opened = cx
                .background_spawn(async move { editor::open(editor.as_deref(), &location) })
                .await;
            if let Err(error) = opened {
                let detail = format!("{error:#}. Revisa `editor` en config.toml.");
                let _ = cx.update(|window, cx| {
                    drop(window.prompt(
                        PromptLevel::Warning,
                        "No se pudo abrir el editor",
                        Some(&detail),
                        &["Entendido"],
                        cx,
                    ));
                });
            }
        })
        .detach();
    }

    /// Coincidencias en pantalla, indicando cuál es la actual.
    pub(super) fn matches(&self, top: i64, lines: usize) -> Vec<(Match, bool)> {
        let Some(search) = &self.search else {
            return Vec::new();
        };
        let first = search.matches.partition_point(|found| found.end.0 < top);
        search.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(_, found)| found.start.0 < top + lines as i64)
            .map(|(index, found)| (*found, search.current == Some(first + index)))
            .collect()
    }

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            return search
                .field
                .update(cx, |field, cx| field.select_all(window, cx));
        }
        // Lo seleccionado suele ser lo que se quiere buscar.
        let selected = self.session.read(cx).term().lock().selection_to_string();
        let text = selected
            .filter(|text| !text.contains('\n'))
            .unwrap_or_default();
        let field = cx.new(|cx| TextField::new(text, window, cx));
        let events = cx.subscribe_in(&field, window, |view, _, event, window, cx| match event {
            FieldEvent::Changed => view.search(false, cx),
            FieldEvent::Submit { shift } => view.step_match(*shift, cx),
            FieldEvent::Cancel => view.close_search(window, cx),
            FieldEvent::Blur => {}
        });
        self.search = Some(Search {
            field,
            matches: Vec::new(),
            current: None,
            task: None,
            refresh: None,
            _events: events,
        });
        self.search(false, cx);
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Busca en segundo plano. Al repetirla porque hay salida nueva, `keep` conserva la
    /// coincidencia en la que se estaba y no mueve la vista.
    fn search(&mut self, keep: bool, cx: &mut Context<Self>) {
        let term = self.session.read(cx).term().clone();
        let Some(search) = &mut self.search else {
            return;
        };
        let text = search.field.read(cx).text().to_owned();
        let results = cx.background_spawn(async move {
            let mut matches = Vec::new();
            if let Some(mut searcher) = Searcher::new(&text) {
                while searcher.step(&term.lock(), &mut matches) {}
            }
            matches
        });
        search.task = Some(cx.spawn(async move |view, cx| {
            let matches = results.await;
            // Falla solo si la terminal ya se ha cerrado.
            let _ = view.update(cx, |view, cx| view.show_matches(matches, keep, cx));
        }));
    }

    fn show_matches(&mut self, matches: Vec<Match>, keep: bool, cx: &mut Context<Self>) {
        let bottom = {
            let term = self.session.read(cx).term().lock();
            let last = term.history_size() + term.screen_lines() - term.grid().display_offset();
            (last as i64 - 1, usize::MAX)
        };
        let Some(search) = &mut self.search else {
            return;
        };
        let previous = search.current.and_then(|index| search.matches.get(index));
        let anchor = previous
            .filter(|_| keep)
            .map_or(bottom, |found| found.start);
        // La más cercana hacia arriba: en un terminal lo interesante suele ser lo último.
        let before = matches.partition_point(|found| found.start <= anchor);
        search.current = (!matches.is_empty()).then(|| before.saturating_sub(1));
        search.matches = matches;
        if !keep {
            self.reveal_match(cx);
        }
        cx.notify();
    }

    /// La salida nueva puede traer coincidencias. Se agrupa para no buscar en cada frame.
    fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        if search.refresh.is_some() {
            return;
        }
        search.refresh = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let _ = view.update(cx, |view, cx| {
                if let Some(search) = &mut view.search {
                    search.refresh = None;
                }
                view.search(true, cx);
            });
        }));
    }

    /// Pasa a otra coincidencia, dando la vuelta en los extremos.
    fn step_match(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let count = search.matches.len();
        if let Some(current) = &mut search.current {
            *current = (*current + if down { 1 } else { count - 1 }) % count;
        }
        self.reveal_match(cx);
        cx.notify();
    }

    /// Desplaza el historial si la coincidencia actual no se ve, dejándola en el centro.
    fn reveal_match(&self, cx: &App) {
        let found = self
            .search
            .as_ref()
            .and_then(|search| search.matches.get(search.current?));
        let Some(found) = found else { return };
        let mut term = self.session.read(cx).term().lock();
        let (history, lines) = (term.history_size() as i64, term.screen_lines() as i64);
        let offset = term.grid().display_offset() as i64;
        let line = found.start.0 - history;
        // Bajo la orden fija tampoco se ve.
        let covered = sticky(&term).map_or(0, |it| i64::from(it.last - it.first + 1));
        if (covered - offset..lines - offset).contains(&line) {
            return;
        }
        let wanted = (lines / 2 - line).clamp(0, history);
        term.scroll_display(Scroll::Delta((wanted - offset) as i32));
    }

    fn render_search(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let search = self.search.as_ref()?;
        let position = match search.current {
            Some(current) => format!("{}/{}", current + 1, search.matches.len()),
            None if search.field.read(cx).text().is_empty() => String::new(),
            None => "Nada".to_owned(),
        };
        let bar = div()
            .w(px(280.))
            .min_w_0()
            .h(px(32.))
            .occlude()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(10.))
            .pr(px(6.))
            .rounded(px(8.))
            .shadow_lg()
            .border_1()
            .border_color(theme::hsla(theme::active()))
            .bg(theme::hsla(theme::hover()))
            .text_size(px(12.5))
            .text_color(theme::hsla(theme::FOREGROUND))
            .child(search.field.clone())
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(theme::hsla(theme::MUTED))
                    .child(position),
            )
            .child(
                button("older", "chevron-up")
                    .on_click(cx.listener(|view, _, _, cx| view.step_match(false, cx))),
            )
            .child(
                button("newer", "chevron-down")
                    .on_click(cx.listener(|view, _, _, cx| view.step_match(true, cx))),
            )
            .child(
                button("close-search", "x")
                    .on_click(cx.listener(|view, _, window, cx| view.close_search(window, cx))),
            );
        // Se encoge con el panel en lugar de salirse por la izquierda.
        Some(
            div()
                .absolute()
                .top(px(4.))
                .left(px(8.))
                .right(px(12.))
                .flex()
                .justify_end()
                .child(bar),
        )
    }

    /// Flechas para ir de una orden a otra. La búsqueda ocupa su sitio.
    fn render_steps(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("steps")
            .absolute()
            .top(px(4.))
            .right(px(12.))
            .occlude()
            .flex()
            .p(px(2.))
            .rounded(px(6.))
            .bg(theme::hsla(theme::hover()))
            .opacity(0.6)
            .hover(|style| style.opacity(1.))
            .child(
                button("previous-command", "chevron-up").on_click(cx.listener(
                    |view, _, window, cx| {
                        view.step_command(true, window, cx);
                    },
                )),
            )
            .child(button("next-command", "chevron-down").on_click(cx.listener(
                |view, _, window, cx| {
                    view.step_command(false, window, cx);
                },
            )))
    }

    fn render_to_end(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .bottom(px(10.))
            .right(px(12.))
            .occlude()
            .p(px(3.))
            .rounded(px(8.))
            .shadow_lg()
            .border_1()
            .border_color(theme::hsla(theme::active()))
            .bg(theme::hsla(theme::hover()))
            .child(button("to-end", "arrow-down-to-line").on_click(cx.listener(
                |view, _, _, cx| {
                    view.selected_command = None;
                    view.scroll(Scroll::Bottom, cx);
                },
            )))
    }

    fn mode(&self, cx: &App) -> TermMode {
        *self.session.read(cx).term().lock().mode()
    }

    /// Envía lo que ha escrito el usuario: vuelve al final y quita la selección.
    fn type_bytes(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.selected_command = None;
        let session = self.session.read(cx);
        {
            let mut term = session.term().lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        session.write(bytes);
        cx.notify();
    }

    fn scroll(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.session.read(cx).term().lock().scroll_display(scroll);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Con la búsqueda abierta, las teclas que no usa el campo llegan aquí de rebote.
        if !self.composing.is_empty() || !self.focus.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let mods = mods(keystroke.modifiers);
        if self.suggestion_key(&keystroke.key, mods, cx) {
            return cx.stop_propagation();
        }
        if keystroke.key == "escape" && self.selected_command.take().is_some() {
            cx.notify();
            return cx.stop_propagation();
        }
        let mode = self.mode(cx);

        let only_shift = Mods {
            shift: true,
            ..Default::default()
        };
        if mods == only_shift && !mode.contains(TermMode::ALT_SCREEN) {
            let scroll = match keystroke.key.as_str() {
                "pageup" => Some(Scroll::PageUp),
                "pagedown" => Some(Scroll::PageDown),
                _ => None,
            };
            if let Some(scroll) = scroll {
                self.scroll(scroll, cx);
                return cx.stop_propagation();
            }
        }

        let bytes = input::key_bytes(&keystroke.key, mods, mode).or_else(|| {
            // Al mantener una letra, macOS abriría el menú de acentos en vez de repetirla.
            let text = keystroke.key_char.as_ref()?;
            let repeats = event.is_held && !mods.ctrl && !mods.cmd;
            repeats.then(|| text.clone().into_bytes())
        });
        if let Some(bytes) = bytes {
            self.type_bytes(bytes, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn selected_command(&self) -> Option<usize> {
        self.selected_command
    }

    /// Icono del proyecto en el que está.
    pub fn project_icon(&self) -> Option<&'static str> {
        self.suggestion.candidates.icon()
    }

    /// Elige la orden anterior o la siguiente y la lleva a la vista. Después de la última vuelve
    /// al final. Si se ha subido a mano, cuenta desde lo que se ve.
    fn step_command(&mut self, older: bool, window: &Window, cx: &mut Context<Self>) {
        let mut term = self.session.read(cx).term().lock();
        let commands = commands(&term);
        if commands.is_empty() {
            drop(term);
            return window.play_system_bell();
        }
        let (offset, lines) = (
            term.grid().display_offset() as i32,
            term.screen_lines() as i32,
        );
        self.selected_command = step(&commands, self.selected_command, older, offset, lines);
        match self.selected_command {
            Some(back) => {
                let prompt = commands[commands.len() - 1 - back].prompt;
                if !(-offset..lines - offset).contains(&prompt) {
                    let wanted = (-prompt).clamp(0, term.history_size() as i32);
                    term.scroll_display(Scroll::Delta(wanted - offset));
                }
            }
            None => term.scroll_display(Scroll::Bottom),
        }
        drop(term);
        cx.notify();
    }

    /// Copia lo que escribió la orden elegida, o la última. La señala para que se vea cuál es.
    fn copy_output(&mut self, _: &CopyOutput, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.selected_command.unwrap_or(0);
        let text = {
            let term = self.session.read(cx).term().lock();
            nth_command(&term, back).and_then(|command| output(&term, &command))
        };
        let Some(text) = text else {
            return window.play_system_bell();
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.selected_command = Some(back);
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.session.read(cx).term().lock().selection_to_string();
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let bytes = input::paste_bytes(&text, self.mode(cx));
            self.type_bytes(bytes, cx);
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let mut term = self.session.read(cx).term().lock();
        let start = GridPoint::new(term.topmost_line(), Column(0));
        let end = GridPoint::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
        drop(term);
        cx.notify();
    }

    /// Va al principio de la orden fija arriba, si es eso lo que se ve en la fila.
    fn open_sticky(&mut self, row: usize, cx: &mut Context<Self>) -> bool {
        let mut term = self.session.read(cx).term().lock();
        let Some(sticky) = sticky(&term).filter(|it| (row as i32) <= it.last - it.first) else {
            return false;
        };
        let offset = term.grid().display_offset() as i32;
        term.scroll_display(Scroll::Delta(-sticky.prompt - offset));
        drop(term);
        cx.notify();
        true
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        cx.emit(TerminalEvent::Pressed);
        let Some(layout) = self.layout else { return };
        let (cell, side) = layout.cell_at(event.position);
        let mods = mods(event.modifiers);

        if event.button == MouseButton::Left && self.open_sticky(cell.line, cx) {
            return;
        }
        if mods.cmd && event.button == MouseButton::Left {
            return self.open_link(event.position, window, cx);
        }
        if !mods.shift
            && let Some(button) = button_code(event.button)
            && let Some(report) =
                input::mouse_report(button, true, mods, cell.column.0, cell.line, self.mode(cx))
        {
            self.reported_button = Some(button);
            self.reported_cell = Some(cell);
            self.session.read(cx).write(report);
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }

        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            count if count >= 3 => SelectionType::Lines,
            _ if mods.alt => SelectionType::Block,
            _ => SelectionType::Simple,
        };
        let mut term = self.session.read(cx).term().lock();
        let point = viewport_to_point(term.grid().display_offset(), cell);
        match &mut term.selection {
            Some(selection) if mods.shift => selection.update(point, side),
            selection => *selection = Some(Selection::new(kind, point, side)),
        }
        drop(term);
        self.selecting = true;
        cx.notify();
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.layout else { return };
        let (cell, side) = layout.cell_at(event.position);

        if self.selecting {
            let mut term = self.session.read(cx).term().lock();
            // Arrastrar fuera de la grilla desplaza el historial.
            if event.position.y < layout.bounds.top() {
                term.scroll_display(Scroll::Delta(1));
            } else if event.position.y > layout.bounds.bottom() {
                term.scroll_display(Scroll::Delta(-1));
            }
            let point = viewport_to_point(term.grid().display_offset(), cell);
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
            }
            drop(term);
            return cx.notify();
        }

        if event.modifiers.platform && hovered {
            return self.find_link(event.position, cx);
        }
        self.clear_link(cx);
        // Puede haber otra cosa encima, como la barra flotante.
        if !hovered && self.reported_button.is_none() {
            return;
        }
        let mods = mods(event.modifiers);
        let mode = self.mode(cx);
        let wanted = mode.contains(TermMode::MOUSE_MOTION)
            || self.reported_button.is_some() && mode.contains(TermMode::MOUSE_DRAG);
        if !wanted || mods.shift || self.reported_cell == Some(cell) {
            return;
        }
        self.reported_cell = Some(cell);
        let button = self.reported_button.unwrap_or(3) + 32;
        if let Some(report) =
            input::mouse_report(button, true, mods, cell.column.0, cell.line, mode)
        {
            self.session.read(cx).write(report);
        }
    }

    pub(super) fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let button = button_code(event.button);
        if button.is_some() && button == self.reported_button {
            self.reported_button = None;
            if let Some((layout, button)) = self.layout.zip(button) {
                let (cell, _) = layout.cell_at(event.position);
                let report = input::mouse_report(
                    button,
                    false,
                    mods(event.modifiers),
                    cell.column.0,
                    cell.line,
                    self.mode(cx),
                );
                if let Some(report) = report {
                    self.session.read(cx).write(report);
                }
            }
        }
        if event.button == MouseButton::Left && self.selecting {
            self.selecting = false;
            let mut term = self.session.read(cx).term().lock();
            if term.selection.as_ref().is_some_and(Selection::is_empty) {
                term.selection = None;
            }
            drop(term);
            cx.notify();
        }
    }

    pub(super) fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(layout) = self.layout else { return };
        if event.touch_phase == TouchPhase::Started {
            self.scroll_remainder = px(0.);
        }
        let delta = event.delta.pixel_delta(layout.cell.height);
        // Con Mayús, macOS entrega la rueda como horizontal.
        self.scroll_remainder += if event.modifiers.shift && delta.y == px(0.) {
            delta.x
        } else {
            delta.y
        };
        let lines = (self.scroll_remainder / layout.cell.height).trunc();
        if lines == 0. {
            return;
        }
        self.scroll_remainder -= layout.cell.height * lines;

        let (cell, _) = layout.cell_at(event.position);
        let action = input::scroll_action(
            lines as i32,
            mods(event.modifiers),
            cell.column.0,
            cell.line,
            self.mode(cx),
        );
        match action {
            ScrollAction::Display(lines) => self.scroll(Scroll::Delta(lines), cx),
            ScrollAction::Write(bytes) => self.session.read(cx).write(bytes),
        }
    }
}

/// Botón pequeño de los que flotan sobre la terminal.
fn button(id: &'static str, name: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .size(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .hover(|style| style.bg(theme::hsla(theme::active())))
        .child(icon::control(name, px(13.), theme::hsla(theme::MUTED)))
}

/// Nombre corto de una carpeta, para usarlo de título.
pub fn folder_name(path: &Path) -> String {
    if std::env::var_os("HOME").is_some_and(|home| path.as_os_str() == home) {
        return "~".to_owned();
    }
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Primera palabra de `text`, con los espacios que lleve delante.
fn next_word(text: &str) -> &str {
    let start = text.len() - text.trim_start().len();
    let end = text[start..]
        .find(char::is_whitespace)
        .map_or(text.len(), |end| start + end);
    &text[..end]
}

fn mods(modifiers: Modifiers) -> Mods {
    Mods {
        shift: modifiers.shift,
        alt: modifiers.alt,
        ctrl: modifiers.control,
        cmd: modifiers.platform,
    }
}

fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

/// El sistema solo ve el texto a medio componer: lo ya escrito pertenece al programa.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<u16> = self.composing.encode_utf16().collect();
        let end = range.end.min(units.len());
        let start = range.start.min(end);
        *adjusted = Some(start..end);
        Some(String::from_utf16_lossy(&units[start..end]))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.composing.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composing.is_empty()).then(|| 0..self.composing.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing.clear();
        self.type_bytes(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composing = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (full_screen, scrolled) = {
            let term = self.session.read(cx).term().lock();
            let full_screen = term.mode().contains(TermMode::ALT_SCREEN);
            (full_screen, term.grid().display_offset() > 0)
        };
        let steps = self.has_commands && !full_screen && self.search.is_none();
        let content = div().size_full().px(MARGIN).pb(px(6.));
        let content = match &self.error {
            Some(error) => content
                .text_size(px(13.))
                .text_color(theme::hsla(theme::ERROR))
                .child(error.clone()),
            None => content.child(TerminalElement::new(cx.entity())),
        };
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::copy_output))
            .on_action(cx.listener(|view, _: &PreviousCommand, window, cx| {
                view.step_command(true, window, cx);
            }))
            .on_action(cx.listener(|view, _: &NextCommand, window, cx| {
                view.step_command(false, window, cx);
            }))
            .on_action(cx.listener(|view, _: &FindOlder, window, cx| {
                if view.search.is_some() {
                    view.step_match(false, cx);
                } else {
                    view.find(&Find, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &FindNewer, _, cx| view.step_match(true, cx)))
            .child(content)
            .children(self.render_search(cx))
            .children(steps.then(|| self.render_steps(cx)))
            .children(scrolled.then(|| self.render_to_end(cx)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{KeyBinding, ScrollDelta, TestAppContext, VisualTestContext, point, size};

    use super::{
        super::{commands::prompts, pty_session::install_integration},
        *,
    };

    fn layout(width: f32, height: f32) -> GridLayout {
        let bounds = Bounds::new(point(px(10.), px(40.)), size(px(width), px(height)));
        GridLayout::new(bounds, size(px(8.), px(16.)))
    }

    #[test]
    fn grid_size_never_collapses() {
        let grid = |width, height| {
            let layout = layout(width, height);
            (layout.cols, layout.lines)
        };
        assert_eq!(grid(640., 384.), (80, 24));
        assert_eq!(grid(647., 399.), (80, 24));
        assert_eq!(grid(0., 0.), (2, 1));
        assert_eq!(grid(-50., -50.), (2, 1));
    }

    #[test]
    fn cell_at_clamps_to_grid() {
        let layout = layout(640., 384.);
        let at = |x, y| {
            let (cell, side) = layout.cell_at(point(px(x), px(y)));
            (cell.line, cell.column.0, side)
        };
        assert_eq!(at(10., 40.), (0, 0, Side::Left));
        assert_eq!(at(31., 57.), (1, 2, Side::Right));
        assert_eq!(at(-100., -100.), (0, 0, Side::Left));
        assert_eq!(at(9999., 9999.), (23, 79, Side::Right));
    }

    /// Ventana de prueba con un programa real detrás.
    fn open<'a>(
        script: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TerminalView>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            cx.bind_keys([
                KeyBinding::new("cmd-c", Copy, None),
                KeyBinding::new("cmd-v", Paste, None),
                KeyBinding::new("cmd-a", SelectAll, None),
                KeyBinding::new("cmd-f", Find, None),
                KeyBinding::new("cmd-g", FindOlder, None),
            ]);
        });
        let options = tty::Options {
            shell: Some(tty::Shell::new(
                "/bin/sh".into(),
                vec!["-c".into(), script.into()],
            )),
            ..Default::default()
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let view = TerminalView::new(options, window, cx);
            window.focus(&view.focus, cx);
            view
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn screen(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> String {
        cx.run_until_parked();
        view.read_with(cx, |view, cx| view.text(cx))
    }

    #[track_caller]
    fn wait_for(view: &Entity<TerminalView>, cx: &mut VisualTestContext, text: &str) {
        let start = Instant::now();
        loop {
            let screen = screen(view, cx);
            if screen.contains(text) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "no aparece {text:?} en {screen:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn cell_position(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        line: usize,
        col: f32,
    ) -> Point<Pixels> {
        let layout = view.read_with(cx, |view, _| view.layout).unwrap();
        layout.bounds.origin
            + point(
                layout.cell.width * col,
                layout.cell.height * (line as f32 + 0.5),
            )
    }

    fn drag(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        from: (usize, f32),
        to: (usize, f32),
    ) {
        let start = cell_position(view, cx, from.0, from.1);
        let end = cell_position(view, cx, to.0, to.1);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    }

    fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|_, cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
    }

    #[gpui::test]
    fn typing_reaches_the_program(cx: &mut TestAppContext) {
        let (view, cx) = open("stty -echoctl; echo listo; cat -v", cx);
        wait_for(&view, cx, "listo");
        cx.simulate_input("ñu @#");
        cx.simulate_keystrokes("enter");
        wait_for(&view, cx, "ñu @#");
        cx.simulate_keystrokes("alt-left f5 enter");
        wait_for(&view, cx, "^[b^[[15~");
    }

    #[gpui::test]
    fn dead_keys_show_while_composing_and_send_only_the_result(cx: &mut TestAppContext) {
        let (view, cx) = open("echo listo; cat", cx);
        wait_for(&view, cx, "listo");
        view.update_in(cx, |view, window, cx| {
            view.replace_and_mark_text_in_range(None, "´", None, window, cx);
            assert_eq!(view.marked_text_range(window, cx), Some(0..1));
        });
        cx.run_until_parked();
        assert!(!screen(&view, cx).contains('´'));
        view.update_in(cx, |view, window, cx| {
            view.replace_text_in_range(None, "á", window, cx);
            assert_eq!(view.marked_text_range(window, cx), None);
        });
        wait_for(&view, cx, "á");
        assert!(!screen(&view, cx).contains('´'));
    }

    #[gpui::test]
    fn dragging_selects_and_copies(cx: &mut TestAppContext) {
        let (view, cx) = open("printf 'uno dos tres\\ncuatro'; cat", cx);
        wait_for(&view, cx, "cuatro");
        drag(&view, cx, (0, 4.1), (0, 6.9));
        cx.simulate_keystrokes("cmd-c");
        assert_eq!(clipboard(cx).as_deref(), Some("dos"));

        drag(&view, cx, (0, 8.1), (1, 1.9));
        cx.simulate_keystrokes("cmd-c");
        assert_eq!(clipboard(cx).as_deref(), Some("tres\ncu"));

        // Un clic quita la selección, y copiar sin selección no toca el portapapeles.
        drag(&view, cx, (0, 0.2), (0, 0.2));
        cx.simulate_keystrokes("cmd-c");
        assert_eq!(clipboard(cx).as_deref(), Some("tres\ncu"));
    }

    #[gpui::test]
    fn paste_and_osc52_use_the_clipboard(cx: &mut TestAppContext) {
        // "hola" en base64.
        let (view, cx) = open("printf '\\033]52;c;aG9sYQ==\\007listo\\n'; cat", cx);
        wait_for(&view, cx, "listo");
        // El texto ya está en la grilla, pero el aviso a la interfaz puede venir de camino.
        let start = Instant::now();
        while clipboard(cx).as_deref() != Some("hola") {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            cx.run_until_parked();
        }
        cx.simulate_keystrokes("cmd-v");
        wait_for(&view, cx, "hola");
    }

    #[gpui::test]
    fn wheel_moves_through_history_and_typing_returns(cx: &mut TestAppContext) {
        let (view, cx) = open("seq -f 'linea%g.' 1 200; cat", cx);
        wait_for(&view, cx, "linea200.");
        let position = cell_position(&view, cx, 1, 1.);
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., 1000.)),
            ..Default::default()
        });
        assert!(screen(&view, cx).contains("linea1."));
        cx.simulate_input("x");
        assert!(screen(&view, cx).contains("linea200."));
    }

    #[gpui::test]
    fn mouse_mode_sends_clicks_to_the_program(cx: &mut TestAppContext) {
        let (view, cx) = open(
            "stty raw -echo; printf '\\033[?1000h\\033[?1006hlisto'; cat -v",
            cx,
        );
        wait_for(&view, cx, "listo");
        drag(&view, cx, (2, 3.5), (2, 3.5));
        // `cat` acumula su salida: el cierre del modo raw no hace falta, basta con verlo llegar.
        wait_for(&view, cx, "^[[<0;4;3M^[[<0;4;3m");
    }

    #[gpui::test]
    fn resizing_the_window_resizes_the_program(cx: &mut TestAppContext) {
        let (view, cx) = open(
            "trap 'stty size' WINCH; echo listo; while :; do sleep 0.02; done",
            cx,
        );
        wait_for(&view, cx, "listo");
        cx.simulate_resize(size(px(500.), px(300.)));
        cx.run_until_parked();
        let layout = view.read_with(cx, |view, _| view.layout).unwrap();
        wait_for(&view, cx, &format!("{} {}", layout.lines, layout.cols));
        cx.simulate_resize(size(px(1.), px(1.)));
        cx.run_until_parked();
        let layout = view.read_with(cx, |view, _| view.layout).unwrap();
        assert_eq!((layout.cols, layout.lines), (2, 1));
    }

    /// zsh de verdad, con la integración y una carpeta personal temporal que es un proyecto Cargo.
    fn open_zsh<'a>(
        name: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TerminalView>, &'a mut VisualTestContext) {
        let home = std::env::temp_dir().join(format!("rusterm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        std::fs::write(home.join(".zshrc"), "PS1='listo> '; RPS1='derecha'").unwrap();
        std::fs::write(home.join("Cargo.toml"), "[package]\nname='a'").unwrap();
        let integration = install_integration(home.join("shell")).unwrap();

        cx.executor().allow_parking();
        cx.update(|cx| {
            cx.set_global(Autocomplete(Arc::new(Engine::new(
                home.join("completions"),
            ))));
        });
        let options = tty::Options {
            shell: Some(tty::Shell::new("/bin/zsh".into(), vec![])),
            working_directory: Some(home.clone()),
            env: [
                ("HOME", home.as_path()),
                ("ZDOTDIR", integration.as_path()),
                ("TERM", std::path::Path::new("xterm-256color")),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_str().unwrap().to_owned()))
            .into(),
            ..Default::default()
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let view = TerminalView::new(options, window, cx);
            // Solo se sugiere en la ventana activa.
            window.activate_window();
            window.focus(&view.focus, cx);
            view
        });
        wait_for(&view, cx, "listo>");
        wait_for_input(&view, cx, "");
        (view, cx)
    }

    #[track_caller]
    fn wait_for_view(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        what: &str,
        done: impl Fn(&TerminalView, &App) -> bool,
    ) {
        let start = Instant::now();
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |view, cx| done(view, cx)) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "no llega {what:?}; sugerencia {:?}, pantalla {:?}",
                view.read_with(cx, |view, _| view.suggestion.rest.clone()),
                screen(view, cx)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn wait_for_input(view: &Entity<TerminalView>, cx: &mut VisualTestContext, text: &str) {
        wait_for_view(view, cx, text, |view, cx| {
            view.session.read(cx).input().as_deref() == Some(text)
        });
    }

    #[track_caller]
    fn wait_for_suggestion(
        view: &Entity<TerminalView>,
        cx: &mut VisualTestContext,
        text: Option<&str>,
    ) {
        wait_for_view(view, cx, text.unwrap_or("nada"), |view, _| {
            view.suggestion() == text && view.suggestion.visible == text.is_some()
        });
    }

    #[gpui::test]
    fn suggests_accepts_and_dismisses(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("sugerir", cx);
        cx.simulate_input("cargo te");
        wait_for_suggestion(&view, cx, Some("st"));
        assert!(
            !screen(&view, cx).contains("test"),
            "todavía no se ha escrito"
        );
        cx.simulate_keystrokes("right");
        wait_for_input(&view, cx, "cargo test");
        wait_for_suggestion(&view, cx, None);

        // Palabra a palabra.
        cx.simulate_keystrokes("ctrl-u");
        wait_for_input(&view, cx, "");
        cx.simulate_input("cargo build --");
        wait_for_suggestion(&view, cx, Some("release"));
        cx.simulate_keystrokes("ctrl-u");
        cx.simulate_input("car");
        wait_for_suggestion(&view, cx, Some("go run"));
        cx.simulate_keystrokes("alt-right");
        wait_for_input(&view, cx, "cargo");
        wait_for_suggestion(&view, cx, Some(" run"));

        // Esc descarta hasta que la línea cambia, y no llega al shell.
        cx.simulate_keystrokes("escape");
        wait_for_suggestion(&view, cx, None);
        cx.simulate_input(" ");
        wait_for_suggestion(&view, cx, Some("run"));

        // Con el cursor en medio no se sugiere, y la flecha vuelve a ser una flecha.
        cx.simulate_keystrokes("left");
        wait_for_suggestion(&view, cx, None);
        cx.simulate_keystrokes("right");
        wait_for_suggestion(&view, cx, Some("run"));
    }

    #[gpui::test]
    fn executed_commands_are_remembered_unless_they_do_not_exist(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("historial", cx);
        cx.simulate_input("echo recordado");
        wait_for_input(&view, cx, "echo recordado");
        cx.simulate_keystrokes("enter");
        wait_for_input(&view, cx, "");
        cx.simulate_input("e");
        wait_for_suggestion(&view, cx, Some("cho recordado"));
        cx.simulate_keystrokes("ctrl-u");
        wait_for_input(&view, cx, "");

        // Editada por el medio y ejecutada sin volver al final: cuenta la línea completa.
        cx.simulate_input("true b");
        wait_for_input(&view, cx, "true b");
        cx.simulate_keystrokes("left");
        cx.simulate_input("a");
        cx.simulate_keystrokes("enter");
        wait_for_input(&view, cx, "");
        cx.simulate_input("true");
        wait_for_suggestion(&view, cx, Some(" ab"));
        cx.simulate_keystrokes("ctrl-u");

        cx.simulate_input("ordeninexistente");
        wait_for_input(&view, cx, "ordeninexistente");
        cx.simulate_keystrokes("enter");
        wait_for_input(&view, cx, "");
        cx.simulate_input("orden");
        wait_for_input(&view, cx, "orden");
        wait_for_suggestion(&view, cx, None);
    }

    #[gpui::test]
    fn programs_cannot_forge_the_edited_line(cx: &mut TestAppContext) {
        let (view, cx) = open("printf '\\033]6973;clave;1;cargo te\\007listo'; cat", cx);
        wait_for(&view, cx, "listo");
        view.read_with(cx, |view, cx| {
            assert_eq!(view.session.read(cx).input(), None);
        });
    }

    fn cmd() -> Modifiers {
        Modifiers {
            platform: true,
            ..Default::default()
        }
    }

    #[gpui::test]
    fn cmd_click_opens_urls_and_nothing_else_does(cx: &mut TestAppContext) {
        let (view, cx) = open("printf 'ver https://a.es/x ya'; cat", cx);
        wait_for(&view, cx, "ya");
        let url = cell_position(&view, cx, 0, 8.);
        cx.simulate_click(url, Modifiers::default());
        let position = cell_position(&view, cx, 0, 1.);
        cx.simulate_click(position, cmd());
        cx.run_until_parked();
        assert_eq!(cx.opened_url(), None);

        cx.simulate_mouse_move(url, None, cmd());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let link = view.link().expect("debería subrayarse");
            assert_eq!((link.start.column.0, link.end.column.0), (4, 17));
        });

        // Una salida nueva no lo borra.
        cx.simulate_input("z");
        wait_for(&view, cx, "yaz");
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(view.link().is_some()));

        cx.simulate_click(url, cmd());
        cx.run_until_parked();
        assert_eq!(cx.opened_url().as_deref(), Some("https://a.es/x"));

        cx.simulate_mouse_move(url, None, Modifiers::default());
        view.read_with(cx, |view, _| assert_eq!(view.link(), None));
    }

    #[gpui::test]
    fn cmd_click_opens_existing_files_in_the_editor(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("rusterm-{}-editor", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        std::fs::write(folder.join("a.rs"), "").unwrap();
        // El «editor» deja constancia de lo que recibe.
        let editor = folder.join("editor.sh");
        std::fs::write(&editor, "echo \"$1\" > \"$(dirname \"$0\")/abierto\"").unwrap();
        cx.update(|cx| {
            cx.set_global(Config {
                editor: Some(format!("sh {} {{file}}:{{line}}:{{col}}", editor.display())),
                ..Default::default()
            });
        });
        let script = format!(
            "cd {}; echo '  --> a.rs:15:5'; echo 'b.rs:1:1'; echo listo; cat",
            folder.display()
        );
        let (view, cx) = open(&script, cx);
        wait_for(&view, cx, "listo");
        let start = Instant::now();
        while view.read_with(cx, |view, cx| view.cwd(cx)) != Some(folder.clone()) {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(300));
            cx.run_until_parked();
        }

        let position = cell_position(&view, cx, 1, 2.);
        cx.simulate_mouse_move(position, None, cmd());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.link(), None, "b.rs no existe")
        });

        let position = cell_position(&view, cx, 0, 8.);
        cx.simulate_click(position, cmd());
        cx.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(folder.join("abierto"))
                .unwrap()
                .trim(),
            format!("{}:15:5", folder.join("a.rs").display())
        );
    }

    fn matches(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> (Option<usize>, usize) {
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let search = view.search.as_ref().expect("búsqueda abierta");
            (search.current, search.matches.len())
        })
    }

    #[gpui::test]
    fn finding_walks_the_history(cx: &mut TestAppContext) {
        let (view, cx) = open("seq -f 'linea%g.' 1 300; cat", cx);
        wait_for(&view, cx, "linea300.");
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("LINEA");
        assert_eq!(matches(&view, cx).1, 0, "con mayúsculas distingue");
        cx.simulate_keystrokes("cmd-backspace");
        cx.simulate_input("linea1");
        // 1, 10-19 y 100-199; empieza por la última.
        assert_eq!(matches(&view, cx), (Some(110), 111));
        assert!(screen(&view, cx).contains("linea199."));
        cx.simulate_keystrokes("enter");
        assert_eq!(matches(&view, cx).0, Some(109));
        cx.simulate_keystrokes("shift-enter shift-enter");
        assert_eq!(matches(&view, cx).0, Some(0), "da la vuelta");
        assert!(screen(&view, cx).contains("linea1."));
        cx.simulate_keystrokes("cmd-g");
        assert_eq!(matches(&view, cx).0, Some(110));

        // Nada de lo escrito en el campo llega al programa, y después el teclado vuelve.
        cx.simulate_keystrokes("left escape");
        view.read_with(cx, |view, _| assert!(view.search.is_none()));
        cx.simulate_input("fin");
        wait_for(&view, cx, "fin");
        assert!(!screen(&view, cx).contains("LINEA"));
    }

    #[gpui::test]
    fn new_output_updates_the_matches_without_moving(cx: &mut TestAppContext) {
        let (view, cx) = open("echo aguja; cat", cx);
        wait_for(&view, cx, "aguja");
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("aguja");
        assert_eq!(matches(&view, cx), (Some(0), 1));
        view.read_with(cx, |view, cx| view.run("otra aguja", cx));
        let start = Instant::now();
        // El eco del terminal y lo que repite `cat`.
        while matches(&view, cx) != (Some(0), 3) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{:?}",
                matches(&view, cx)
            );
            cx.executor().advance_clock(SEARCH_DELAY * 2);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    fn commands_can_be_visited_and_their_output_copied(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("ordenes", cx);
        cx.update(|_, cx| {
            cx.bind_keys([
                KeyBinding::new("cmd-up", PreviousCommand, None),
                KeyBinding::new("cmd-down", NextCommand, None),
                KeyBinding::new("cmd-shift-c", CopyOutput, None),
            ]);
        });
        for (command, last) in [
            ("seq -f 'n%g.' 1 200", "n200."),
            ("echo dos; echo tres", "tres"),
        ] {
            cx.simulate_input(command);
            wait_for_input(&view, cx, command);
            cx.simulate_keystrokes("enter");
            wait_for(&view, cx, last);
            wait_for_input(&view, cx, "");
        }
        cx.simulate_keystrokes("cmd-shift-c");
        assert_eq!(clipboard(cx).as_deref(), Some("dos\ntres"));

        cx.simulate_keystrokes("cmd-up");
        assert!(screen(&view, cx).contains("seq -f"), "la lleva a la vista");
        cx.simulate_keystrokes("cmd-up cmd-shift-c");
        let copied = clipboard(cx).unwrap();
        assert!(copied.starts_with("n1.\nn2.") && copied.ends_with("n200."));

        cx.simulate_keystrokes("cmd-down");
        view.read_with(cx, |view, _| assert_eq!(view.selected_command, Some(0)));
        cx.simulate_keystrokes("cmd-down");
        view.read_with(cx, |view, _| assert_eq!(view.selected_command, None));
        assert!(screen(&view, cx).contains("tres"));
        cx.simulate_keystrokes("cmd-up escape");
        view.read_with(cx, |view, _| assert_eq!(view.selected_command, None));
    }

    #[track_caller]
    fn click(cx: &mut VisualTestContext, button: &'static str) {
        cx.run_until_parked();
        let bounds = cx.debug_bounds(button).expect(button);
        cx.simulate_click(bounds.center(), Modifiers::default());
    }

    #[gpui::test]
    fn buttons_walk_the_commands_and_return_to_the_end(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("botones", cx);
        assert!(cx.debug_bounds("previous-command").is_none());
        for (command, last) in [
            ("seq -f 'n%g.' 1 200", "n200."),
            ("seq -f 'm%g.' 1 200", "m200."),
        ] {
            cx.simulate_input(command);
            wait_for_input(&view, cx, command);
            cx.simulate_keystrokes("enter");
            wait_for(&view, cx, last);
            wait_for_input(&view, cx, "");
        }
        assert!(cx.debug_bounds("to-end").is_none(), "ya está al final");

        click(cx, "previous-command");
        assert!(screen(&view, cx).contains("m1."));

        // Dentro de su salida, la orden queda fija arriba y un clic en ella lleva a su principio.
        view.update(cx, |view, cx| view.scroll(Scroll::Delta(-5), cx));
        assert!(!screen(&view, cx).contains("m1."));
        drag(&view, cx, (0, 3.5), (0, 3.5));
        assert!(screen(&view, cx).contains("m1."));
        view.read_with(cx, |view, cx| {
            assert!(view.session.read(cx).term().lock().selection.is_none());
        });

        click(cx, "previous-command");
        assert!(screen(&view, cx).contains("n1."));
        click(cx, "next-command");
        assert!(screen(&view, cx).contains("m1."));

        click(cx, "to-end");
        assert!(screen(&view, cx).contains("m200."));
        cx.run_until_parked();
        assert!(cx.debug_bounds("to-end").is_none());
        view.read_with(cx, |view, _| assert_eq!(view.selected_command, None));

        // Los programas a pantalla completa y la búsqueda se quedan con todo el sitio.
        cx.simulate_input("printf '\\033[?1049hdentro'; read; printf '\\033[?1049l'");
        cx.simulate_keystrokes("enter");
        wait_for(&view, cx, "dentro");
        cx.run_until_parked();
        assert!(cx.debug_bounds("previous-command").is_none());
    }

    #[gpui::test]
    fn blank_rows_surround_the_divider_and_the_command(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("hueco", cx);
        let rows = |view: &TerminalView, cx: &App| {
            let text = view.text(cx);
            let rows = text.trim_end().lines();
            let first = |row: &str| row.split("  ").next().unwrap_or_default().to_owned();
            rows.map(first).collect::<Vec<_>>()
        };
        cx.simulate_input("echo hola");
        wait_for_input(&view, cx, "echo hola");
        cx.simulate_keystrokes("enter");
        wait_for_view(&view, cx, "filas en blanco", |view, cx| {
            let expected = ["listo> echo hola", "", "hola", "", "", "listo>"];
            rows(view, cx).ends_with(&expected.map(str::to_owned))
        });
        wait_for_input(&view, cx, "");
        cx.simulate_input("clear");
        wait_for_input(&view, cx, "clear");
        cx.simulate_keystrokes("enter");
        wait_for_view(&view, cx, "solo la del prompt", |view, cx| {
            rows(view, cx) == ["", "listo>"]
        });
        wait_for_input(&view, cx, "");

        // En el borde inferior también queda sitio debajo de lo que se escribe.
        cx.simulate_input("seq 200");
        wait_for_input(&view, cx, "seq 200");
        cx.simulate_keystrokes("enter");
        wait_for(&view, cx, "200");
        wait_for_input(&view, cx, "");
        view.read_with(cx, |view, cx| {
            let term = view.session.read(cx).term().lock();
            let line = term.grid().cursor.point.line.0;
            assert_eq!(line, term.bottommost_line().0 - 1);
        });
    }

    #[gpui::test]
    fn the_prompt_stays_marked_when_zsh_draws_it_again(cx: &mut TestAppContext) {
        let (view, cx) = open_zsh("repintar", cx);
        let marked = |view: &TerminalView, cx: &App| {
            let term = view.session.read(cx).term().lock();
            let line = term.grid().cursor.point.line.0;
            let prompts = prompts(&term, line, line);
            // Lleva una fila en blanco encima y otra debajo.
            let rows = prompts.iter().map(|it| (it.first, it.last));
            rows.eq([(line - 1, line + 1)])
        };
        wait_for_view(&view, cx, "prompt marcado", marked);
        cx.simulate_input("echo hola");
        wait_for_input(&view, cx, "echo hola");
        cx.simulate_keystrokes("enter");
        wait_for_input(&view, cx, "");

        cx.simulate_keystrokes("ctrl-l");
        wait_for_view(&view, cx, "pantalla limpia", |view, cx| {
            let text = view.text(cx);
            text.contains("listo>") && !text.contains("hola")
        });
        wait_for_view(&view, cx, "marca tras Ctrl+L", marked);

        cx.simulate_resize(size(px(500.), px(300.)));
        cx.simulate_input("true");
        wait_for_input(&view, cx, "true");
        wait_for_view(&view, cx, "marca tras cambiar el tamaño", marked);
    }
}
