//! Vista raíz: une el modelo de Espacios con las terminales y coloca la barra lateral.

use std::{collections::HashMap, path::Path, rc::Rc, time::Duration};

use alacritty_terminal::tty;
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent, ParentElement, Pixels,
    PromptButton, PromptLevel, Render, ScrollDelta, ScrollEvent, SharedString, Styled,
    Subscription, SystemNotification, Task, Window, canvas, div, px,
};

use crate::{
    app::{
        ActivateTab, AddSpace, ChangeSpaceIcon, ChangeTerminalIcon, CloseTerminal, Minimize,
        NewTerminal, NextSpace, PreviousSpace, Quit, RecolorSpace, RemoveSpace, RenameSpace,
        RenameTerminal, TogglePin, ToggleSidebar, ZoomIn, ZoomOut, ZoomReset,
    },
    config::{Config, Zoom},
    sidebar::{
        SIDEBAR_WIDTH,
        icon_picker::{IconPicker, PickerEvent},
        space_mark,
        store::Store,
        swipe::{Step, Swipe, THRESHOLD},
        workspace::{Section, Space, TabId, Workspace},
    },
    terminal::terminal_view::{TerminalEvent, TerminalView, folder_name},
    text_field::{FieldEvent, TextField},
    theme,
};

const TITLEBAR_HEIGHT: Pixels = px(36.);
/// Zona del borde izquierdo que abre la barra oculta.
const EDGE_WIDTH: Pixels = px(8.);
/// Tiempo en el borde antes de abrirla: cruzarlo de paso no cuenta.
const EDGE_DELAY: Duration = Duration::from_millis(120);
const SLIDE: Duration = Duration::from_millis(140);

/// Una orden más corta que esto no se señala.
const NOTABLE: Duration = Duration::from_secs(1);
/// Una orden al menos así de larga avisa con una notificación.
const NOTIFY: Duration = Duration::from_secs(10);

/// Crea las opciones del shell para un directorio.
pub type ShellFactory = Rc<dyn Fn(Option<&Path>) -> tty::Options>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    Space,
    Tab(TabId),
}

/// Barra flotante mientras la fija está oculta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlay {
    Hidden,
    Open,
    Closing,
}

/// Qué contar de una terminal en la barra.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    #[default]
    Idle,
    /// Lleva un rato con una orden.
    Running,
    /// Ha terminado y aún no se ha visto.
    Done,
    Failed,
}

struct Terminal {
    view: Entity<TerminalView>,
    status: Status,
    /// Espera antes de mostrar una orden como en marcha: las rápidas no deben parpadear.
    running_soon: Option<Task<()>>,
    _events: Subscription,
}

struct Picking {
    target: EditTarget,
    picker: Entity<IconPicker>,
    _events: Subscription,
}

struct Editing {
    target: EditTarget,
    editor: Entity<TextField>,
    _events: Subscription,
}

pub struct MainView {
    workspace: Workspace,
    store: Store,
    shell: ShellFactory,
    terminals: HashMap<TabId, Terminal>,
    /// Recibe el teclado cuando no hay ninguna terminal a la vista.
    focus: FocusHandle,
    editing: Option<Editing>,
    picking: Option<Picking>,
    swipe: Swipe,
    /// Último cambio de Espacio y cuántos van, para animar cada uno.
    slide: Option<(Step, usize)>,
    overlay: Overlay,
    overlay_timer: Option<Task<()>>,
    /// Hay un aviso de cierre esperando respuesta.
    confirming: bool,
    _activation: Subscription,
}

const NOTIFICATION_TAG: &str = "terminal-";

/// Duración como se diría en voz alta.
fn describe(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, seconds) => format!("{minutes} min {seconds} s"),
        (hours, minutes, _) => format!("{hours} h {minutes} min"),
    }
}

/// Lo que se quiere cerrar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    Tab(TabId),
    Window,
    App,
}

impl MainView {
    pub fn new(
        workspace: Workspace,
        store: Store,
        shell: ShellFactory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            workspace,
            store,
            shell,
            terminals: HashMap::new(),
            focus: cx.focus_handle(),
            editing: None,
            picking: None,
            swipe: Swipe::default(),
            slide: None,
            overlay: Overlay::Hidden,
            overlay_timer: None,
            confirming: false,
            _activation: cx.observe_window_activation(window, |view, window, cx| {
                view.mark_seen(window);
                cx.notify();
            }),
        };
        cx.set_global(Zoom(view.workspace.zoom));
        // Lo que estaba a la vista al cerrar vuelve a estarlo.
        if view.workspace.space().active().is_some() {
            view.sync(window, cx);
        } else {
            view.new_terminal(window, cx);
        }
        let main = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            main.update(cx, |view, cx| view.may_close(window, cx))
                .unwrap_or(true)
        });
        view
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    fn active_terminal(&self) -> Option<&Entity<TerminalView>> {
        let id = self.workspace.space().active()?;
        Some(&self.terminals.get(&id)?.view)
    }

    /// Texto de una fila: el nombre puesto a mano o, si no, lo que diga el terminal.
    pub fn label(&self, id: TabId, cx: &App) -> SharedString {
        let Some(tab) = self.workspace.tab(id) else {
            return SharedString::default();
        };
        if !tab.name.is_empty() {
            return tab.name.clone().into();
        }
        self.terminals
            .get(&id)
            .and_then(|terminal| terminal.view.read(cx).label(cx))
            .or_else(|| tab.cwd.as_deref().map(folder_name))
            .unwrap_or_else(|| "Terminal".to_owned())
            .into()
    }

    /// Aplica un cambio al modelo y pone al día terminales, foco, título y disco.
    pub fn change_workspace<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> R,
    ) -> R {
        let result = change(&mut self.workspace);
        self.sync(window, cx);
        result
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.workspace.space().active()
            && !self.terminals.contains_key(&id)
        {
            // Una fila restaurada está activa sin haberse encendido aún.
            self.workspace.activate(id);
            self.start(id, window, cx);
        }
        if self.editing.is_none() && self.picking.is_none() {
            let focus = match self.active_terminal() {
                Some(view) => view.focus_handle(cx),
                None => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        if let Some(view) = self.active_terminal().cloned() {
            view.update(cx, |view, cx| view.refresh(cx));
        }
        self.mark_seen(window);
        self.update_title(window, cx);
        self.store.save(&self.workspace);
        cx.notify();
    }

    pub fn status(&self, id: TabId) -> Status {
        self.terminals
            .get(&id)
            .map(|terminal| terminal.status)
            .unwrap_or_default()
    }

    /// Lo más importante que ha pasado sin verse en un Espacio.
    pub fn space_status(&self, space: &Space) -> Status {
        let news = space
            .tabs()
            .map(|tab| self.status(tab.id))
            .filter(|status| *status >= Status::Done);
        news.max().unwrap_or_default()
    }

    /// Las terminales a la vista dejan de tener novedades.
    fn mark_seen(&mut self, window: &Window) {
        if !window.is_window_active() {
            return;
        }
        for id in self.workspace.visible() {
            if let Some(terminal) = self.terminals.get_mut(&id)
                && terminal.status >= Status::Done
            {
                terminal.status = Status::Idle;
            }
        }
    }

    fn command_started(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminals.get_mut(&id) else {
            return;
        };
        terminal.running_soon = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(NOTABLE).await;
            // Falla solo si la ventana ya no existe.
            let _ = view.update(cx, |view, cx| {
                if let Some(terminal) = view.terminals.get_mut(&id) {
                    terminal.status = Status::Running;
                    cx.notify();
                }
            });
        }));
    }

    fn command_ended(
        &mut self,
        id: TabId,
        command: &str,
        code: Option<i32>,
        elapsed: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = window.is_window_active();
        let seen = active && self.workspace.visible().contains(&id);
        // 130 es Ctrl+C: lo ha parado quien lo mira.
        let failed = code.is_some_and(|code| code != 0 && code != 130);
        let Some(terminal) = self.terminals.get_mut(&id) else {
            return;
        };
        terminal.running_soon = None;
        terminal.status = match failed {
            _ if seen || elapsed < NOTABLE => Status::Idle,
            true => Status::Failed,
            false => Status::Done,
        };
        if !active && elapsed >= NOTIFY {
            self.notify_ended(
                id,
                command,
                failed.then_some(code).flatten(),
                elapsed,
                window,
                cx,
            );
        }
        cx.notify();
    }

    fn notify_ended(
        &self,
        id: TabId,
        command: &str,
        failure: Option<i32>,
        elapsed: Duration,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (handle, main) = (window.window_handle(), cx.weak_entity());
        cx.on_system_notification_response(move |response, cx| {
            let id = response.tag.strip_prefix(NOTIFICATION_TAG);
            let Some(id) = id.and_then(|id| id.parse().ok()) else {
                return;
            };
            cx.activate(true);
            // Falla solo si la ventana ya no existe.
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                main.update(cx, |view, cx| view.reveal(id, window, cx))
            });
        });
        let command = match command.trim() {
            "" => "La orden",
            command => command,
        };
        let elapsed = describe(elapsed);
        let body = match failure {
            Some(code) => format!("Ha fallado tras {elapsed} (código {code})"),
            None => format!("Ha terminado en {elapsed}"),
        };
        cx.show_system_notification(SystemNotification {
            tag: format!("{NOTIFICATION_TAG}{id}").into(),
            title: format!("{} · {command}", self.label(id, cx)).into(),
            body: body.into(),
            actions: Vec::new(),
        });
    }

    /// Lleva a una terminal, esté en el Espacio que esté.
    fn reveal(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(space) = self.workspace.space_of(id) {
            self.switch_space(window, cx, |workspace| workspace.select_space(space));
            self.activate_tab(id, window, cx);
        }
    }

    fn start(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.tab(id) else {
            return;
        };
        let options = (self.shell)(tab.cwd.as_deref());
        let command = tab.command.clone();
        let view = cx.new(|cx| TerminalView::new(options, window, cx));
        if let Some(command) = command {
            view.read(cx).run(&command, cx);
        }
        let events = cx.subscribe_in(
            &view,
            window,
            move |main, _, event, window, cx| match event {
                TerminalEvent::Run(command) => {
                    main.new_terminal(window, cx);
                    if let Some(view) = main.active_terminal() {
                        view.read(cx).run(command, cx);
                    }
                }
                TerminalEvent::Exited => main.close_tab(id, window, cx),
                TerminalEvent::CommandStarted => main.command_started(id, cx),
                TerminalEvent::CommandEnded {
                    command,
                    code,
                    elapsed,
                } => main.command_ended(id, command, *code, *elapsed, window, cx),
                TerminalEvent::LabelChanged => {
                    let terminal = main.terminals.get(&id);
                    if let Some(cwd) = terminal.and_then(|it| it.view.read(cx).cwd(cx)) {
                        main.workspace.set_session_cwd(id, cwd);
                        main.store.save(&main.workspace);
                    }
                    main.update_title(window, cx);
                    cx.notify();
                }
            },
        );
        self.terminals.insert(
            id,
            Terminal {
                view,
                status: Status::Idle,
                running_soon: None,
                _events: events,
            },
        );
    }

    fn update_title(&self, window: &mut Window, cx: &App) {
        window.set_window_title(&self.title(cx));
    }

    fn title(&self, cx: &App) -> SharedString {
        match self.workspace.space().active() {
            Some(id) => self.label(id, cx),
            None => self.workspace.space().name.clone().into(),
        }
    }

    pub fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self
            .active_terminal()
            .and_then(|view| view.read(cx).cwd(cx));
        self.change_workspace(window, cx, |workspace| workspace.open(cwd));
    }

    pub fn activate_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.change_workspace(window, cx, |workspace| workspace.activate(id));
    }

    pub fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.terminals.remove(&id);
        let target = EditTarget::Tab(id);
        self.editing.take_if(|editing| editing.target == target);
        self.picking.take_if(|picking| picking.target == target);
        self.change_workspace(window, cx, |workspace| workspace.close(id));
        if !self.workspace.has_open() {
            self.store.flush();
            window.remove_window();
        }
    }

    /// Cierra, preguntando antes si se interrumpiría algo.
    pub fn request_close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close(Closing::Tab(id), window, cx);
    }

    fn request_close(&mut self, closing: Closing, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.running(closing, cx);
        if running.is_empty() {
            return self.finish_closing(closing, window, cx);
        }
        if self.confirming {
            return;
        }
        let message = match closing {
            Closing::Tab(id) => format!("¿Cerrar «{}»?", self.label(id, cx)),
            Closing::Window | Closing::App => "¿Cerrar rust-term?".to_owned(),
        };
        let detail = match &running[..] {
            [one] => format!("Se detendrá {one}."),
            many => format!("Se detendrán {}:\n{}", many.len(), many.join("\n")),
        };
        self.confirming = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            Some(&detail),
            &[PromptButton::ok("Cerrar"), PromptButton::cancel("Cancelar")],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            let accepted = answer.await == Ok(0);
            // Falla solo si la ventana ya no existe.
            let _ = view.update_in(cx, |view, window, cx| {
                view.confirming = false;
                if accepted {
                    view.finish_closing(closing, window, cx);
                }
            });
        })
        .detach();
    }

    /// Programas en marcha en lo que se quiere cerrar, con la terminal en la que están.
    fn running(&self, closing: Closing, cx: &App) -> Vec<String> {
        if !Config::get(cx).confirm_close {
            return Vec::new();
        }
        let affected = |id: &TabId| match closing {
            Closing::Tab(closing) => *id == closing,
            Closing::Window | Closing::App => true,
        };
        let mut running: Vec<(TabId, String)> = self
            .terminals
            .iter()
            .filter(|(id, _)| affected(id))
            .filter_map(|(id, terminal)| Some((*id, terminal.view.read(cx).running(cx)?)))
            .collect();
        running.sort();
        running
            .into_iter()
            .map(|(id, program)| format!("{program} en «{}»", self.label(id, cx)))
            .collect()
    }

    fn finish_closing(&mut self, closing: Closing, window: &mut Window, cx: &mut Context<Self>) {
        match closing {
            Closing::Tab(id) => self.close_tab(id, window, cx),
            Closing::Window => {
                self.store.flush();
                window.remove_window();
            }
            Closing::App => {
                self.store.flush();
                cx.quit();
            }
        }
    }

    /// Respuesta al botón rojo: si hay que preguntar, la ventana se cierra después.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.running(Closing::Window, cx).is_empty() {
            self.store.flush();
            return true;
        }
        self.request_close(Closing::Window, window, cx);
        false
    }

    /// Cambia el tamaño de letra de toda la app. `None` vuelve al configurado.
    fn zoom(&mut self, step: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let zoom = step.map_or(0., |step| self.workspace.zoom + step);
        let zoom = Config::get(cx).clamp_zoom(zoom);
        cx.set_global(Zoom(zoom));
        self.change_workspace(window, cx, |workspace| workspace.zoom = zoom);
        // Las terminales no se repintan solas: no ha cambiado su contenido.
        window.refresh();
    }

    pub fn toggle_pin(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let first_session = self.workspace.space().sessions.first().map(|tab| tab.id);
        let (section, before) = match self.workspace.section_of(id) {
            Some(Section::Pins) => (Section::Sessions, first_session),
            Some(Section::Sessions) => (Section::Pins, None),
            None => return,
        };
        self.move_tab(id, section, before, window, cx);
    }

    /// Lleva una fila a una sección, delante de `before` o al final.
    pub fn move_tab(
        &mut self,
        id: TabId,
        section: Section,
        before: Option<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.label(id, cx).to_string();
        let cwd = self
            .terminals
            .get(&id)
            .and_then(|terminal| terminal.view.read(cx).cwd(cx));
        self.change_workspace(window, cx, |workspace| {
            match (workspace.section_of(id), section) {
                (Some(Section::Sessions), Section::Pins) => workspace.pin(id, name, cwd),
                (Some(Section::Pins), Section::Sessions) => workspace.unpin(id),
                _ => {}
            }
            workspace.reorder(id, before);
        });
    }

    pub fn edit(&mut self, target: EditTarget, window: &mut Window, cx: &mut Context<Self>) {
        let text = match target {
            EditTarget::Space => self.workspace.space().name.clone(),
            EditTarget::Tab(id) => self.label(id, cx).to_string(),
        };
        let editor = cx.new(|cx| TextField::new(text, window, cx));
        let events = cx.subscribe_in(&editor, window, |view, _, event, window, cx| {
            match event {
                FieldEvent::Changed => return,
                FieldEvent::Submit { .. } | FieldEvent::Blur => view.commit_name(cx),
                FieldEvent::Cancel => view.editing = None,
            }
            view.sync(window, cx);
        });
        self.picking = None;
        self.editing = Some(Editing {
            target,
            editor,
            _events: events,
        });
        self.reveal_sidebar(cx);
    }

    /// Aplica el nombre que se está escribiendo y cierra el campo.
    fn commit_name(&mut self, cx: &App) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let name = editing.editor.read(cx).text();
        match editing.target {
            EditTarget::Space => self.workspace.rename_space(name),
            EditTarget::Tab(id) => self.workspace.rename_tab(id, name),
        }
    }

    /// Cambia de Espacio. Lo que se estuviera editando pertenece al que se deja.
    pub fn switch_space(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace),
    ) {
        self.commit_name(cx);
        self.picking = None;
        let before = self.workspace.current();
        self.change_workspace(window, cx, change);
        let after = self.workspace.current();
        if before != after {
            let step = if after > before {
                Step::Next
            } else {
                Step::Previous
            };
            let count = self.slide.map_or(0, |(_, count)| count + 1);
            self.slide = Some((step, count));
        }
    }

    pub fn slide(&self) -> Option<(Step, usize)> {
        self.slide
    }

    /// Devuelve `true` si el scroll es un gesto horizontal y no debe llegar a nadie más.
    fn swiped(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // macOS convierte Mayús+rueda en scroll horizontal; aquí significa historial.
        if event.modifiers.shift {
            return false;
        }
        let (x, y) = match event.delta {
            ScrollDelta::Pixels(delta) => (delta.x.as_f32(), delta.y.as_f32()),
            // Una muesca de rueda es un paso, por pequeño que sea el valor que dé el sistema.
            ScrollDelta::Lines(delta) => {
                let notch = |lines: f32| {
                    if lines == 0. {
                        0.
                    } else {
                        THRESHOLD * lines.signum()
                    }
                };
                (notch(delta.x), notch(delta.y))
            }
        };
        let now = cx.background_executor().now();
        let (horizontal, step) = self.swipe.scroll(x, y, event.touch_phase, now);
        if let Some(step) = step {
            self.switch_space(window, cx, |workspace| workspace.step_space(step));
        }
        horizontal
    }

    pub fn pick_icon(&mut self, target: EditTarget, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_name(cx);
        let (name, icon) = match target {
            EditTarget::Space => {
                let space = self.workspace.space();
                (space.name.clone().into(), space.icon.clone())
            }
            EditTarget::Tab(id) => {
                let icon = self.workspace.tab(id).and_then(|tab| tab.icon.clone());
                (self.label(id, cx), icon)
            }
        };
        let title = format!("Icono de {name}").into();
        let picker = cx.new(|cx| IconPicker::new(title, icon, window, cx));
        let events = cx.subscribe_in(&picker, window, |view, _, event, window, cx| {
            let Some(picking) = view.picking.take() else {
                return;
            };
            view.change_workspace(window, cx, |workspace| match (event, picking.target) {
                (PickerEvent::Pick(icon), EditTarget::Space) => {
                    workspace.set_space_icon(icon.clone());
                }
                (PickerEvent::Pick(icon), EditTarget::Tab(id)) => {
                    workspace.set_tab_icon(id, icon.clone());
                }
                (PickerEvent::Close, _) => {}
            });
        });
        self.picking = Some(Picking {
            target,
            picker,
            _events: events,
        });
        self.reveal_sidebar(cx);
    }

    pub fn icon_picker(&self) -> Option<Entity<IconPicker>> {
        Some(self.picking.as_ref()?.picker.clone())
    }

    /// Con la barra oculta, la abre flotando: hace falta para ver lo que se edita.
    fn reveal_sidebar(&mut self, cx: &mut Context<Self>) {
        if !self.workspace.sidebar_visible {
            self.set_overlay(Overlay::Open, cx);
        }
        cx.notify();
    }

    pub fn editor_for(&self, target: EditTarget) -> Option<Entity<TextField>> {
        let editing = self.editing.as_ref()?;
        (editing.target == target).then(|| editing.editor.clone())
    }

    /// Avisa de un problema con `config.toml`. La app sigue con los valores por defecto.
    pub fn report_config_error(&self, detail: &str, window: &mut Window, cx: &mut Context<Self>) {
        drop(window.prompt(
            PromptLevel::Warning,
            "Hay un error en config.toml",
            Some(detail),
            &["Entendido"],
            cx,
        ));
    }

    fn remove_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.change_workspace(window, cx, Workspace::remove_space) {
            // Se responde solo: el aviso no ofrece ninguna decisión.
            drop(window.prompt(
                PromptLevel::Info,
                "Este Espacio no se puede eliminar",
                Some("Cierra sus terminales y suelta sus pines antes. El último Espacio siempre se conserva."),
                &["Entendido"],
                cx,
            ));
        }
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_overlay(Overlay::Hidden, cx);
        self.change_workspace(window, cx, |workspace| {
            workspace.sidebar_visible = !workspace.sidebar_visible;
        });
    }

    fn set_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.overlay = overlay;
        self.overlay_timer = (overlay == Overlay::Closing).then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(SLIDE).await;
                // Falla solo si la ventana ya no existe.
                let _ = view.update(cx, |view, cx| view.set_overlay(Overlay::Hidden, cx));
            })
        });
        cx.notify();
    }

    fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.workspace.sidebar_visible {
            return;
        }
        let x = event.position.x;
        match self.overlay {
            // Con un botón pulsado se está seleccionando texto, no buscando la barra.
            Overlay::Hidden if x <= EDGE_WIDTH && event.pressed_button.is_none() => {
                if self.overlay_timer.is_none() {
                    self.overlay_timer = Some(cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(EDGE_DELAY).await;
                        let _ = view.update(cx, |view, cx| view.set_overlay(Overlay::Open, cx));
                    }));
                }
            }
            Overlay::Hidden => self.overlay_timer = None,
            Overlay::Open if x > SIDEBAR_WIDTH => self.close_overlay(cx),
            Overlay::Open | Overlay::Closing => {}
        }
    }

    fn pointer_left(&mut self, cx: &mut Context<Self>) {
        match self.overlay {
            Overlay::Hidden => self.overlay_timer = None,
            Overlay::Open => self.close_overlay(cx),
            Overlay::Closing => {}
        }
    }

    fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.editing.is_none() && self.picking.is_none() && !cx.has_active_drag() {
            self.set_overlay(Overlay::Closing, cx);
        }
    }

    fn render_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let opening = match self.overlay {
            Overlay::Hidden => return None,
            Overlay::Open => true,
            Overlay::Closing => false,
        };
        let panel = div()
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .occlude()
            .shadow_lg()
            .child(self.render_sidebar(cx));
        let id = if opening { "sidebar-in" } else { "sidebar-out" };
        let animation = Animation::new(SLIDE).with_easing(gpui::ease_out_quint());
        Some(
            panel
                .with_animation(id, animation, move |panel, progress| {
                    let hidden = if opening { 1. - progress } else { progress };
                    panel.left(-SIDEBAR_WIDTH * hidden)
                })
                .into_any_element(),
        )
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        // Escucha de ventana: el puntero puede saltar fuera de la barra sin pasar por su borde.
        let pointer = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (moved, scrolled) = (view.clone(), view.clone());
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase.capture()
                        && scrolled.update(cx, |view, cx| view.swiped(event, window, cx))
                    {
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        moved.update(cx, |view, cx| view.pointer_moved(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase.capture() {
                        view.update(cx, |view, cx| view.pointer_left(cx));
                    }
                });
            },
        );
        let titlebar = div()
            .h(TITLEBAR_HEIGHT)
            .flex_none()
            .px(px(80.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .gap(px(7.))
            .text_color(theme::hsla(theme::MUTED))
            // Sin la barra a la vista, aquí se sabe en qué Espacio se está.
            .children(
                (!self.workspace.sidebar_visible)
                    .then(|| space_mark(self.workspace.space(), px(13.), 1.)),
            )
            .child(div().truncate().child(self.title(cx)));
        let content = match self.active_terminal() {
            Some(terminal) => div().flex_1().min_h_0().child(terminal.clone()),
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(theme::hsla(theme::MUTED))
                .child("⌘T abre una terminal"),
        };
        let sidebar = self
            .workspace
            .sidebar_visible
            .then(|| self.render_sidebar(cx));

        div()
            .relative()
            .size_full()
            .flex()
            .bg(theme::hsla(theme::background()).opacity(Config::get(cx).background.opacity))
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &NewTerminal, window, cx| {
                view.new_terminal(window, cx);
            }))
            .on_action(cx.listener(|view, _: &CloseTerminal, window, cx| {
                if let Some(id) = view.workspace.space().active() {
                    view.request_close_tab(id, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &Quit, window, cx| {
                view.request_close(Closing::App, window, cx);
            }))
            .on_action(cx.listener(|view, _: &ZoomIn, window, cx| view.zoom(Some(1.), window, cx)))
            .on_action(cx.listener(|view, _: &ZoomOut, window, cx| {
                view.zoom(Some(-1.), window, cx);
            }))
            .on_action(cx.listener(|view, _: &ZoomReset, window, cx| view.zoom(None, window, cx)))
            .on_action(cx.listener(|view, _: &TogglePin, window, cx| {
                if let Some(id) = view.workspace.space().active() {
                    view.toggle_pin(id, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &RenameTerminal, window, cx| {
                if let Some(id) = view.workspace.space().active() {
                    view.edit(EditTarget::Tab(id), window, cx);
                }
            }))
            .on_action(cx.listener(|view, action: &ActivateTab, window, cx| {
                let id = view
                    .workspace
                    .space()
                    .tabs()
                    .nth(action.0)
                    .map(|tab| tab.id);
                if let Some(id) = id {
                    view.activate_tab(id, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &ToggleSidebar, window, cx| {
                view.toggle_sidebar(window, cx);
            }))
            .on_action(cx.listener(|view, _: &NextSpace, window, cx| {
                view.switch_space(window, cx, |workspace| workspace.cycle_space(true));
            }))
            .on_action(cx.listener(|view, _: &PreviousSpace, window, cx| {
                view.switch_space(window, cx, |workspace| workspace.cycle_space(false));
            }))
            .on_action(cx.listener(|view, _: &AddSpace, window, cx| {
                view.switch_space(window, cx, Workspace::add_space);
                view.edit(EditTarget::Space, window, cx);
            }))
            .on_action(cx.listener(|view, _: &RenameSpace, window, cx| {
                view.edit(EditTarget::Space, window, cx);
            }))
            .on_action(cx.listener(|view, _: &ChangeSpaceIcon, window, cx| {
                view.pick_icon(EditTarget::Space, window, cx);
            }))
            .on_action(cx.listener(|view, _: &ChangeTerminalIcon, window, cx| {
                if let Some(id) = view.workspace.space().active() {
                    view.pick_icon(EditTarget::Tab(id), window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &RecolorSpace, window, cx| {
                view.change_workspace(window, cx, Workspace::recolor_space);
            }))
            .on_action(cx.listener(|view, _: &RemoveSpace, window, cx| {
                view.remove_space(window, cx);
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .child(pointer.absolute().size_0())
            .children(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(titlebar)
                    .child(content),
            )
            .children(self.render_overlay(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf, time::Instant};

    use gpui::{
        EntityInputHandler, Modifiers, MouseButton, Point, TestAppContext, TouchPhase,
        VisualTestContext, point,
    };

    use super::*;
    use crate::app::bind_keys;

    fn state_path(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("rust-term-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory.join("state.toml")
    }

    /// Abre la ventana con `cat` en lugar de un shell y el estado en una carpeta temporal.
    fn open<'a>(
        name: &str,
        state: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainView>, &'a mut VisualTestContext, PathBuf) {
        cx.executor().allow_parking();
        cx.update(|cx| bind_keys(&Config::default(), cx).unwrap());
        let path = state_path(name);
        if !state.is_empty() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, state).unwrap();
        }
        let (view, cx) = window(&path, "echo listo; cat", cx);
        (view, cx, path)
    }

    /// Ventana sobre un estado que ya existe, con `script` en cada terminal.
    fn window<'a>(
        path: &Path,
        script: &'static str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainView>, &'a mut VisualTestContext) {
        let shell: ShellFactory = Rc::new(move |cwd| tty::Options {
            shell: Some(tty::Shell::new(
                "/bin/sh".into(),
                vec!["-c".into(), script.into()],
            )),
            working_directory: cwd.map(Path::to_owned),
            ..Default::default()
        });
        let state = path.to_owned();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let (workspace, store) = Store::open(state, cx);
            MainView::new(workspace, store, shell, window, cx)
        });
        cx.run_until_parked();
        (view, cx)
    }

    /// Espera a algo que depende de un proceso real, haciendo avanzar los temporizadores.
    #[track_caller]
    fn wait_until(
        cx: &mut VisualTestContext,
        mut done: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let start = Instant::now();
        loop {
            cx.executor().advance_clock(Duration::from_millis(300));
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "sin respuesta");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn rows(view: &Entity<MainView>, cx: &mut VisualTestContext) -> (Vec<TabId>, Vec<TabId>) {
        view.read_with(cx, |view, _| {
            let ids =
                |tabs: &[crate::sidebar::workspace::Tab]| tabs.iter().map(|tab| tab.id).collect();
            let space: &Space = view.workspace.space();
            (ids(&space.pins), ids(&space.sessions))
        })
    }

    fn active(view: &Entity<MainView>, cx: &mut VisualTestContext) -> Option<TabId> {
        view.read_with(cx, |view, _| view.workspace.space().active())
    }

    fn overlay(view: &Entity<MainView>, cx: &mut VisualTestContext) -> Overlay {
        view.read_with(cx, |view, _| view.overlay)
    }

    fn move_pointer(cx: &mut VisualTestContext, x: f32) {
        cx.simulate_mouse_move(point(px(x), px(300.)), None, Modifiers::default());
    }

    const PINNED: &str = r#"
        [[space]]
        name = "Uno"
        [[space.pin]]
        name = "api"
        cwd = "/usr/lib"
        [[space.pin]]
        name = "eco"
        command = "orden inicial"
        [[space]]
        name = "Dos"
    "#;

    #[gpui::test]
    fn terminals_open_switch_and_close_with_the_keyboard(cx: &mut TestAppContext) {
        let (view, cx, _) = open("teclas", PINNED, cx);
        assert_eq!(rows(&view, cx), (vec![0, 1], vec![2]));
        cx.simulate_keystrokes("cmd-t");
        assert_eq!(active(&view, cx), Some(3));
        cx.simulate_keystrokes("cmd-3");
        assert_eq!(active(&view, cx), Some(2));
        cx.simulate_keystrokes("cmd-9");
        assert_eq!(active(&view, cx), Some(2));
        cx.simulate_keystrokes("cmd-w");
        assert_eq!(rows(&view, cx), (vec![0, 1], vec![3]));
        assert_eq!(active(&view, cx), Some(3));
        view.read_with(cx, |view, _| assert_eq!(view.terminals.len(), 1));
        cx.simulate_keystrokes("cmd-w");
        cx.run_until_parked();
        assert!(
            cx.cx.windows().is_empty(),
            "sin terminales se cierra la ventana"
        );
    }

    #[gpui::test]
    fn typing_goes_only_to_the_visible_terminal(cx: &mut TestAppContext) {
        let (view, cx, _) = open("foco", "", cx);
        cx.simulate_keystrokes("cmd-t");
        let text = |id, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.terminals[&id].view.read(cx).text(cx))
        };
        wait_until(cx, |cx| {
            text(0, cx).contains("listo") && text(1, cx).contains("listo")
        });
        cx.simulate_input("segunda");
        cx.simulate_keystrokes("cmd-1");
        cx.simulate_input("primera");
        wait_until(cx, |cx| {
            text(0, cx).contains("primera") && text(1, cx).contains("segunda")
        });
        assert!(!text(0, cx).contains("segunda"));
    }

    #[gpui::test]
    fn pins_start_on_demand_in_their_directory_and_survive_closing(cx: &mut TestAppContext) {
        let (view, cx, _) = open("pines", PINNED, cx);
        view.read_with(cx, |view, _| assert!(!view.terminals.contains_key(&0)));
        cx.simulate_keystrokes("cmd-1");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).cwd(cx) == Some("/usr/lib".into())
            })
        });
        cx.simulate_keystrokes("cmd-w");
        assert_eq!(rows(&view, cx).0, [0, 1]);
        assert_eq!(active(&view, cx), Some(2));

        cx.simulate_keystrokes("cmd-2");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&1]
                    .view
                    .read(cx)
                    .text(cx)
                    .contains("orden inicial")
            })
        });
    }

    #[gpui::test]
    fn pinning_saves_name_and_directory_to_disk(cx: &mut TestAppContext) {
        let (view, cx, path) = open("fijar", PINNED, cx);
        cx.simulate_keystrokes("cmd-1");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).cwd(cx).is_some()
            })
        });
        // La nueva hereda el directorio de la activa y toma de él su nombre.
        cx.simulate_keystrokes("cmd-t");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| view.label(3, cx) == "lib")
        });
        assert_eq!(cx.window_title().as_deref(), Some("lib"));
        cx.simulate_keystrokes("cmd-d");
        assert_eq!(rows(&view, cx), (vec![0, 1, 3], vec![2]));
        wait_until(cx, |_| {
            fs::read_to_string(&path).is_ok_and(|text| {
                text.contains("name = \"lib\"") && text.matches("cwd = \"/usr/lib\"").count() == 2
            })
        });
        cx.simulate_keystrokes("cmd-d");
        assert_eq!(rows(&view, cx), (vec![0, 1], vec![3, 2]));
    }

    #[gpui::test]
    fn an_exiting_shell_closes_only_its_tab(cx: &mut TestAppContext) {
        let (view, cx, _) = open("salir", "", cx);
        cx.simulate_keystrokes("cmd-t");
        cx.simulate_keystrokes("ctrl-d");
        wait_until(cx, |cx| rows(&view, cx).1 == [0]);
        cx.simulate_keystrokes("ctrl-d");
        wait_until(cx, |cx| cx.cx.windows().is_empty());
    }

    #[gpui::test]
    fn spaces_keep_their_own_terminals(cx: &mut TestAppContext) {
        let (view, cx, _) = open("espacios", PINNED, cx);
        cx.simulate_keystrokes("cmd-alt-right");
        assert_eq!(active(&view, cx), None);
        // Sin terminales aquí, los atajos siguen funcionando y no se cierra lo de otro Espacio.
        cx.simulate_keystrokes("cmd-w");
        cx.simulate_keystrokes("cmd-t");
        assert_eq!(rows(&view, cx), (vec![], vec![3]));
        cx.simulate_keystrokes("cmd-w");
        assert_eq!(active(&view, cx), None);
        cx.simulate_keystrokes("cmd-alt-left");
        assert_eq!(active(&view, cx), Some(2));
    }

    #[gpui::test]
    fn renaming_edits_in_place(cx: &mut TestAppContext) {
        let (view, cx, _) = open("renombrar", "", cx);
        let label = |view: &Entity<MainView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.label(0, cx).to_string())
        };
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).text(cx).contains("listo")
            })
        });
        cx.dispatch_action(RenameTerminal);
        cx.simulate_input("wex");
        cx.simulate_keystrokes("backspace");
        cx.simulate_input("b ñ");
        cx.simulate_keystrokes("enter");
        assert_eq!(label(&view, cx), "web ñ");

        cx.dispatch_action(RenameTerminal);
        cx.simulate_input("otro");
        cx.simulate_keystrokes("escape");
        assert_eq!(label(&view, cx), "web ñ");

        // Al terminar, el teclado vuelve al terminal.
        cx.simulate_input("vuelta");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).text(cx).contains("vuelta")
            })
        });
    }

    #[gpui::test]
    fn clicking_and_dragging_rows(cx: &mut TestAppContext) {
        let (view, cx, _) = open("arrastrar", PINNED, cx);
        cx.simulate_keystrokes("cmd-t");
        // Centros de los dos pines y las dos sesiones, con las medidas de `sidebar_view`:
        // cabecera hasta 72, filas de 30 con 2 de separación y 13 de divisor.
        let rows_at = [87., 119., 162., 194.].map(|y| point(px(60.), px(y)));
        cx.simulate_click(rows_at[2], Modifiers::default());
        assert_eq!(active(&view, cx), Some(2));

        let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_move(
                from + point(px(4.), px(4.)),
                MouseButton::Left,
                Modifiers::default(),
            );
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        };
        drag(cx, rows_at[3], rows_at[2]);
        assert_eq!(rows(&view, cx), (vec![0, 1], vec![3, 2]));
        drag(cx, rows_at[2], rows_at[1]);
        assert_eq!(rows(&view, cx), (vec![0, 3, 1], vec![2]));
    }

    #[gpui::test]
    fn hidden_sidebar_opens_at_the_edge(cx: &mut TestAppContext) {
        let (view, cx, path) = open("borde", "", cx);
        move_pointer(cx, 2.);
        cx.executor().advance_clock(EDGE_DELAY * 2);
        assert_eq!(
            overlay(&view, cx),
            Overlay::Hidden,
            "la barra fija no flota"
        );

        cx.simulate_keystrokes("cmd-s");
        wait_until(cx, |_| {
            fs::read_to_string(&path).is_ok_and(|text| text.contains("sidebar_visible = false"))
        });

        // Cruzar el borde de paso no la abre.
        move_pointer(cx, 2.);
        cx.executor().advance_clock(EDGE_DELAY / 2);
        move_pointer(cx, 300.);
        cx.executor().advance_clock(EDGE_DELAY * 2);
        cx.run_until_parked();
        assert_eq!(overlay(&view, cx), Overlay::Hidden);

        // Seleccionar texto hacia el borde tampoco.
        cx.simulate_mouse_move(
            point(px(2.), px(300.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.executor().advance_clock(EDGE_DELAY * 2);
        cx.run_until_parked();
        assert_eq!(overlay(&view, cx), Overlay::Hidden);

        move_pointer(cx, 2.);
        cx.executor().advance_clock(EDGE_DELAY * 2);
        cx.run_until_parked();
        assert_eq!(overlay(&view, cx), Overlay::Open);
        move_pointer(cx, 100.);
        assert_eq!(overlay(&view, cx), Overlay::Open);
        // Un salto brusco fuera también la recoge.
        move_pointer(cx, 900.);
        assert_eq!(overlay(&view, cx), Overlay::Closing);
        cx.executor().advance_clock(SLIDE * 2);
        cx.run_until_parked();
        assert_eq!(overlay(&view, cx), Overlay::Hidden);

        // Cmd+S con la flotante abierta la deja fija.
        move_pointer(cx, 2.);
        cx.executor().advance_clock(EDGE_DELAY * 2);
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-s");
        assert_eq!(overlay(&view, cx), Overlay::Hidden);
        view.read_with(cx, |view, _| assert!(view.workspace.sidebar_visible));
    }

    fn swipe(cx: &mut VisualTestContext, x: f32) {
        let event = |phase, x| ScrollEvent {
            position: point(px(500.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(x), px(0.))),
            touch_phase: phase,
            ..Default::default()
        };
        cx.simulate_event(event(TouchPhase::Started, 0.));
        for _ in 0..6 {
            cx.simulate_event(event(TouchPhase::Moved, x / 6.));
        }
        cx.simulate_event(event(TouchPhase::Ended, 0.));
    }

    fn space(view: &Entity<MainView>, cx: &mut VisualTestContext) -> usize {
        view.read_with(cx, |view, _| view.workspace.current())
    }

    #[gpui::test]
    fn horizontal_scroll_switches_space(cx: &mut TestAppContext) {
        let (view, cx, _) = open("gesto", PINNED, cx);
        swipe(cx, -150.);
        assert_eq!(space(&view, cx), 1);
        swipe(cx, -150.);
        assert_eq!(space(&view, cx), 1, "no da la vuelta");
        swipe(cx, 150.);
        assert_eq!(space(&view, cx), 0);

        let wheel = |modifiers| ScrollEvent {
            position: point(px(500.), px(300.)),
            delta: ScrollDelta::Lines(point(-0.1, 0.)),
            modifiers,
            ..Default::default()
        };
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.simulate_event(wheel(Modifiers::shift()));
        assert_eq!(space(&view, cx), 0, "con Mayús es historial");
        cx.simulate_event(wheel(Modifiers::default()));
        assert_eq!(space(&view, cx), 1);
    }

    #[gpui::test]
    fn switching_space_while_renaming_keeps_the_name_in_its_space(cx: &mut TestAppContext) {
        let (view, cx, _) = open("renombrar-gesto", PINNED, cx);
        cx.dispatch_action(RenameSpace);
        cx.simulate_input("Casa");
        swipe(cx, -150.);
        view.read_with(cx, |view, _| {
            let names: Vec<_> = view
                .workspace
                .spaces()
                .iter()
                .map(|space| &space.name)
                .collect();
            assert_eq!(names, ["Casa", "Dos"]);
            assert!(view.editing.is_none());
        });
    }

    #[gpui::test]
    fn icons_are_picked_saved_and_removed(cx: &mut TestAppContext) {
        let (view, cx, path) = open("iconos", PINNED, cx);
        cx.simulate_keystrokes("cmd-1");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).text(cx).contains("listo")
            })
        });
        let icon = |view: &Entity<MainView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.workspace.tab(0).unwrap().icon.clone())
        };
        // El icono de la fila activa abre el selector sin activar ni renombrar nada más.
        cx.simulate_click(point(px(24.), px(87.)), Modifiers::default());
        let picker = view
            .read_with(cx, |view, _| view.icon_picker())
            .expect("selector");
        picker.update_in(cx, |picker, window, cx| {
            picker.replace_text_in_range(None, "a", window, cx);
        });
        assert_eq!(icon(&view, cx), None, "una letra no es un icono");
        picker.update_in(cx, |picker, window, cx| {
            picker.replace_text_in_range(None, "🚀", window, cx);
        });
        assert_eq!(icon(&view, cx).as_deref(), Some("🚀"));
        view.read_with(cx, |view, _| assert!(view.picking.is_none()));
        wait_until(cx, |_| {
            fs::read_to_string(&path).is_ok_and(|text| text.contains("icon = \"🚀\""))
        });

        cx.dispatch_action(ChangeTerminalIcon);
        cx.simulate_keystrokes("escape");
        assert_eq!(icon(&view, cx).as_deref(), Some("🚀"));
        view.read_with(cx, |view, _| assert!(view.picking.is_none()));

        cx.dispatch_action(ChangeSpaceIcon);
        let picker = view.read_with(cx, |view, _| view.icon_picker()).unwrap();
        picker.update(cx, |_, cx| cx.emit(PickerEvent::Pick(Some("house".into()))));
        view.read_with(cx, |view, _| {
            assert_eq!(view.workspace.space().icon.as_deref(), Some("house"));
        });
        // Al terminar, el teclado vuelve al terminal.
        cx.simulate_input("vuelta");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).text(cx).contains("vuelta")
            })
        });
    }

    #[gpui::test]
    fn closing_a_terminal_closes_its_editors(cx: &mut TestAppContext) {
        let (view, cx, _) = open("cerrar-editando", "", cx);
        cx.simulate_keystrokes("cmd-t");
        cx.dispatch_action(ChangeTerminalIcon);
        view.update_in(cx, |view, window, cx| view.close_tab(1, window, cx));
        view.read_with(cx, |view, _| assert!(view.picking.is_none()));
        cx.dispatch_action(RenameTerminal);
        cx.simulate_keystrokes("cmd-t");
        view.update_in(cx, |view, window, cx| view.close_tab(0, window, cx));
        view.read_with(cx, |view, _| assert!(view.editing.is_none()));
    }

    #[gpui::test]
    fn everything_comes_back_after_quitting(cx: &mut TestAppContext) {
        let (view, first, path) = open("restaurar", PINNED, cx);
        first.simulate_keystrokes("cmd-1");
        wait_until(first, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&0].view.read(cx).cwd(cx).is_some()
            })
        });
        // Sesión nueva en /usr/lib, con nombre; se queda activa la otra.
        first.simulate_keystrokes("cmd-t cmd-r");
        first.simulate_input("pruebas");
        first.simulate_keystrokes("enter");
        wait_until(first, |cx| {
            view.read_with(cx, |view, _| {
                view.workspace.tab(3).unwrap().cwd == Some("/usr/lib".into())
            })
        });
        first.simulate_keystrokes("cmd-3 cmd-+ cmd-+");
        let before = view.read_with(first, |view, _| {
            view.store.flush();
            view.workspace.clone()
        });

        let (view, cx) = window(&path, "echo listo; cat", cx);
        view.read_with(cx, |view, cx| {
            let space = view.workspace.space();
            assert_eq!(space.pins.len(), 2);
            assert_eq!(space.sessions.len(), 2);
            assert_eq!(space.active(), Some(space.sessions[0].id));
            assert_eq!(view.workspace.zoom, before.zoom);
            assert_eq!(Config::font_size(cx), 15.);
            assert_eq!(view.label(space.sessions[1].id, cx), "pruebas");
            assert_eq!(space.sessions[1].cwd, Some("/usr/lib".into()));
            // Solo arranca lo que se ve.
            assert_eq!(view.terminals.len(), 1);
        });
        cx.simulate_keystrokes("cmd-4");
        view.read_with(cx, |view, _| assert_eq!(view.terminals.len(), 2));
    }

    #[gpui::test]
    fn closing_something_running_asks_first(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| bind_keys(&Config::default(), cx).unwrap());
        // Con `exec` el programa en primer plano es `cat`, no un shell.
        let (view, cx) = window(&state_path("aviso"), "echo listo; exec cat", cx);
        cx.simulate_keystrokes("cmd-t");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| view.running(Closing::App, cx).len() == 2)
        });

        cx.simulate_keystrokes("cmd-w");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancelar");
        cx.run_until_parked();
        assert_eq!(rows(&view, cx).1, [0, 1]);
        cx.simulate_keystrokes("cmd-w");
        cx.simulate_prompt_answer("Cerrar");
        cx.run_until_parked();
        assert_eq!(rows(&view, cx).1, [0]);

        // El botón rojo y Cmd+Q también preguntan, una sola vez.
        assert!(!cx.simulate_close());
        assert!(cx.has_pending_prompt());
        cx.simulate_keystrokes("cmd-q");
        cx.simulate_prompt_answer("Cancelar");
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());

        cx.update(|_, cx| {
            cx.set_global(Config {
                confirm_close: false,
                ..Default::default()
            });
        });
        assert!(cx.simulate_close());
    }

    #[gpui::test]
    fn an_idle_shell_closes_without_asking(cx: &mut TestAppContext) {
        let (view, cx, _) = open("sin-aviso", "", cx);
        cx.simulate_keystrokes("cmd-t");
        wait_until(cx, |cx| {
            view.read_with(cx, |view, cx| {
                view.terminals[&1].view.read(cx).text(cx).contains("listo")
            })
        });
        cx.simulate_keystrokes("cmd-w");
        assert!(!cx.has_pending_prompt());
        assert_eq!(rows(&view, cx).1, [0]);
    }

    #[gpui::test]
    fn zoom_changes_the_grid_and_has_limits(cx: &mut TestAppContext) {
        let (view, cx, _) = open("zoom", "", cx);
        let size = |cx: &mut VisualTestContext| cx.update(|_, cx| Config::font_size(cx));
        cx.simulate_keystrokes("cmd-+ cmd-= cmd--");
        assert_eq!(size(cx), 14.);
        for _ in 0..80 {
            cx.simulate_keystrokes("cmd--");
        }
        assert_eq!(size(cx), 6.);
        cx.simulate_keystrokes("cmd-+");
        assert_eq!(size(cx), 7., "en el límite no se acumula");
        cx.simulate_keystrokes("cmd-0");
        assert_eq!(size(cx), 13.);
        view.read_with(cx, |view, _| assert_eq!(view.workspace.zoom, 0.));
    }

    /// Hace de shell con OSC 133: cada línea recibida termina la orden en curso con ese código y
    /// empieza otra.
    const COMMANDS: &str = r"stty -echo
        begin() { printf '\033]133;B\007\033]133;C\007%s' listo; }
        begin
        while read -r code; do printf '\033]133;D;%s\007' $code; begin; done";

    fn open_commands<'a>(
        name: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainView>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| bind_keys(&Config::default(), cx).unwrap());
        let (view, cx) = window(&state_path(name), COMMANDS, cx);
        cx.update(|window, _| window.activate_window());
        cx.simulate_keystrokes("cmd-t");
        for id in [0, 1] {
            wait_for_status(&view, cx, id, Status::Running);
        }
        (view, cx)
    }

    #[track_caller]
    fn wait_for_status(
        view: &Entity<MainView>,
        cx: &mut VisualTestContext,
        id: TabId,
        status: Status,
    ) {
        wait_until(cx, |cx| {
            view.read_with(cx, |view, _| view.status(id)) == status
        });
    }

    fn finish(view: &Entity<MainView>, cx: &mut VisualTestContext, id: TabId, code: &str) {
        view.read_with(cx, |view, cx| {
            view.terminals[&id].view.read(cx).run(code, cx)
        });
    }

    #[gpui::test]
    fn hidden_terminals_show_how_their_command_ended(cx: &mut TestAppContext) {
        let (view, cx) = open_commands("estado", cx);
        finish(&view, cx, 0, "2");
        // Tras acabar empieza otra orden, que tarda un segundo en señalarse.
        let start = Instant::now();
        while view.read_with(cx, |view, _| view.status(0)) != Status::Failed {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            cx.run_until_parked();
        }
        view.read_with(cx, |view, _| {
            assert_eq!(view.space_status(view.workspace.space()), Status::Failed);
        });
        cx.simulate_keystrokes("cmd-1");
        view.read_with(cx, |view, _| assert_eq!(view.status(0), Status::Idle));
        assert!(
            cx.shown_system_notifications().is_empty(),
            "la app está delante"
        );
    }

    #[gpui::test]
    fn long_commands_notify_when_the_app_is_not_in_front(cx: &mut TestAppContext) {
        let (view, cx) = open_commands("notificar", cx);
        cx.update(|_, cx| cx.set_app_identity("test", "test"));
        cx.simulate_keystrokes("cmd-alt-right");
        cx.deactivate_window();
        cx.executor().advance_clock(Duration::from_secs(75));
        finish(&view, cx, 0, "3");
        wait_until(cx, |cx| !cx.shown_system_notifications().is_empty());
        let shown = cx.shown_system_notifications();
        assert!(
            shown[0].body.starts_with("Ha fallado tras 1 min"),
            "{}",
            shown[0].body
        );
        assert!(shown[0].body.ends_with("(código 3)"));

        cx.simulate_system_notification_response(gpui::SystemNotificationResponse {
            tag: shown[0].tag.clone(),
            action_id: None,
        });
        cx.run_until_parked();
        assert_eq!(space(&view, cx), 0);
        assert_eq!(active(&view, cx), Some(0));
    }

    #[test]
    fn durations_are_easy_to_read() {
        let describe = |seconds| describe(Duration::from_secs(seconds));
        assert_eq!(describe(12), "12 s");
        assert_eq!(describe(123), "2 min 3 s");
        assert_eq!(describe(3840), "1 h 4 min");
    }
}
