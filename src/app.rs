//! Arranque, ventana, menús y atajos globales.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui::{
    Action, App, AppContext, Bounds, KeyBinding, Menu, MenuItem, OsAction, TaskExt,
    TitlebarOptions, WindowBounds, WindowOptions, actions, point, px, size,
};

use crate::{
    autocomplete::{Autocomplete, Engine},
    main_view::MainView,
    sidebar::store::Store,
    terminal::pty_session::{install_integration, launch_directory, shell_options},
};

actions!(
    rust_term,
    [
        Quit,
        Minimize,
        Copy,
        Paste,
        SelectAll,
        NewTerminal,
        CloseTerminal,
        RenameTerminal,
        TogglePin,
        ToggleSidebar,
        NextSpace,
        PreviousSpace,
        AddSpace,
        RenameSpace,
        RecolorSpace,
        RemoveSpace,
    ]
);

/// Activa la fila de la barra con ese índice, empezando en 0.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = rust_term, no_json)]
pub struct ActivateTab(pub usize);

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
        bind_keys(cx);
        cx.set_menus([
            Menu::new("rust-term").items([MenuItem::action("Salir de rust-term", Quit)]),
            Menu::new("Edición").items([
                MenuItem::os_action("Copiar", Copy, OsAction::Copy),
                MenuItem::os_action("Pegar", Paste, OsAction::Paste),
                MenuItem::os_action("Seleccionar todo", SelectAll, OsAction::SelectAll),
            ]),
            Menu::new("Terminal").items([
                MenuItem::action("Nueva terminal", NewTerminal),
                MenuItem::action("Fijar o soltar", TogglePin),
                MenuItem::action("Renombrar", RenameTerminal),
                MenuItem::separator(),
                MenuItem::action("Cerrar", CloseTerminal),
            ]),
            Menu::new("Espacio").items([
                MenuItem::action("Nuevo Espacio", AddSpace),
                MenuItem::action("Renombrar", RenameSpace),
                MenuItem::action("Cambiar color", RecolorSpace),
                MenuItem::action("Eliminar", RemoveSpace),
                MenuItem::separator(),
                MenuItem::action("Siguiente", NextSpace),
                MenuItem::action("Anterior", PreviousSpace),
            ]),
            Menu::new("Ventana").items([
                MenuItem::action("Mostrar u ocultar la barra", ToggleSidebar),
                MenuItem::action("Minimizar", Minimize),
            ]),
        ]);

        cx.set_global(Autocomplete(Arc::new(Engine::new(
            config_directory().join("completions"),
        ))));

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
            cx.new(|cx| {
                let (workspace, store) = Store::open(config_directory().join("state.toml"), cx);
                let launch = launch_directory();
                let integration = install_integration(config_directory().join("shell"));
                let shell = Rc::new(move |cwd: Option<&Path>| {
                    shell_options(cwd.or(launch.as_deref()), integration.as_deref())
                });
                MainView::new(workspace, store, shell, window, cx)
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-t", NewTerminal, None),
        KeyBinding::new("cmd-w", CloseTerminal, None),
        KeyBinding::new("cmd-d", TogglePin, None),
        KeyBinding::new("cmd-s", ToggleSidebar, None),
        KeyBinding::new("cmd-alt-right", NextSpace, None),
        KeyBinding::new("cmd-alt-left", PreviousSpace, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
    ]);
    const NUMBERS: [&str; 9] = [
        "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
    ];
    cx.bind_keys(
        NUMBERS
            .iter()
            .enumerate()
            .map(|(index, keys)| KeyBinding::new(keys, ActivateTab(index), None)),
    );
}

/// `~/.config/rust-term`, para el estado y la configuración.
fn config_directory() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.unwrap_or_default().join(".config/rust-term")
}
