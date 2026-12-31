//! Arranque, ventana, menús y atajos globales.

use std::borrow::Cow;

use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, OsAction, TaskExt, TitlebarOptions,
    WindowBounds, WindowOptions, actions, point, px, size,
};

use crate::terminal::{pty_session::shell_options, terminal_view::TerminalView};

actions!(
    rust_term,
    [Quit, CloseWindow, Minimize, Copy, Paste, SelectAll]
);

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        if let Err(error) = cx
            .text_system()
            .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
        {
            log::error!("no se pudo cargar JetBrains Mono, se usará Menlo: {error:#}");
        }

        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("cmd-a", SelectAll, None),
        ]);
        cx.set_menus([
            Menu::new("rust-term").items([MenuItem::action("Salir de rust-term", Quit)]),
            Menu::new("Edición").items([
                MenuItem::os_action("Copiar", Copy, OsAction::Copy),
                MenuItem::os_action("Pegar", Paste, OsAction::Paste),
                MenuItem::os_action("Seleccionar todo", SelectAll, OsAction::SelectAll),
            ]),
            Menu::new("Ventana").items([
                MenuItem::action("Minimizar", Minimize),
                MenuItem::action("Cerrar", CloseWindow),
            ]),
        ]);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            window_min_size: Some(size(px(320.), px(200.))),
            titlebar: Some(TitlebarOptions {
                title: Some("rust-term".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(11.))),
            }),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            cx.new(|cx| TerminalView::new(shell_options(), window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
