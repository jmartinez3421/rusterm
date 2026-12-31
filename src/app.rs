//! Arranque, ventana, menús y atajos globales.

use std::{
    borrow::Cow,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui::{
    Action, App, AppContext, Bounds, KeyBinding, Menu, MenuItem, OsAction, TaskExt,
    TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions, actions, point, px,
    size,
};

use crate::{
    autocomplete::{Autocomplete, Engine},
    config::Config,
    main_view::MainView,
    sidebar::{icon::Assets, store::Store},
    terminal::pty_session::{install_integration, launch_directory, shell_options},
    theme,
};

actions!(
    rusterm,
    [
        Quit,
        Minimize,
        Copy,
        Paste,
        SelectAll,
        Find,
        FindOlder,
        FindNewer,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SplitRight,
        SplitDown,
        NextPane,
        PreviousPane,
        FlipSplit,
        SeparatePane,
        NewTerminal,
        CloseTerminal,
        RenameTerminal,
        ChangeTerminalIcon,
        TogglePin,
        ToggleSidebar,
        NextSpace,
        PreviousSpace,
        AddSpace,
        RenameSpace,
        ChangeSpaceIcon,
        RecolorSpace,
        RemoveSpace,
    ]
);

/// Activa la fila de la barra con ese índice, empezando en 0.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = rusterm, no_json)]
pub struct ActivateTab(pub usize);

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

pub fn run() {
    gpui_platform::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            if let Err(error) = cx
                .text_system()
                .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
            {
                log::error!("no se pudo cargar JetBrains Mono, se usará Menlo: {error:#}");
            }

            cx.set_app_identity("dev.rusterm.app", "Rusterm");
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            migrate_config(&config_root());
            let loaded = Config::load(&config_directory().join("config.toml"));
            let mut problems: Vec<String> = Vec::new();
            let config = loaded.unwrap_or_else(|error| {
                problems.push(format!("{error:#}"));
                Config::default()
            });
            if let Err(error) = bind_keys(&config, cx) {
                problems.push(format!("{error:#}"));
            }
            if let Some(color) = config.background.rgb() {
                theme::set_background(color);
            }
            let integration = config
                .shell
                .integration
                .then(|| install_integration(config_directory().join("shell")))
                .flatten();
            let window_background = if config.background.opacity < 1. {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            };
            cx.set_global(config);

            cx.set_menus([
                Menu::new("Rusterm").items([MenuItem::action("Salir de Rusterm", Quit)]),
                Menu::new("Edición").items([
                    MenuItem::os_action("Copiar", Copy, OsAction::Copy),
                    MenuItem::os_action("Pegar", Paste, OsAction::Paste),
                    MenuItem::os_action("Seleccionar todo", SelectAll, OsAction::SelectAll),
                    MenuItem::separator(),
                    MenuItem::action("Buscar", Find),
                    MenuItem::action("Coincidencia anterior", FindOlder),
                    MenuItem::action("Coincidencia siguiente", FindNewer),
                ]),
                Menu::new("Terminal").items([
                    MenuItem::action("Nueva terminal", NewTerminal),
                    MenuItem::action("Fijar o soltar", TogglePin),
                    MenuItem::action("Renombrar", RenameTerminal),
                    MenuItem::action("Cambiar icono…", ChangeTerminalIcon),
                    MenuItem::separator(),
                    MenuItem::action("Cerrar", CloseTerminal),
                ]),
                Menu::new("Paneles").items([
                    MenuItem::action("Dividir a la derecha", SplitRight),
                    MenuItem::action("Dividir hacia abajo", SplitDown),
                    MenuItem::separator(),
                    MenuItem::action("Panel siguiente", NextPane),
                    MenuItem::action("Panel anterior", PreviousPane),
                    MenuItem::action("Cambiar entre fila y columna", FlipSplit),
                    MenuItem::action("Separar este panel", SeparatePane),
                ]),
                Menu::new("Espacio").items([
                    MenuItem::action("Nuevo Espacio", AddSpace),
                    MenuItem::action("Renombrar", RenameSpace),
                    MenuItem::action("Cambiar icono…", ChangeSpaceIcon),
                    MenuItem::action("Cambiar color", RecolorSpace),
                    MenuItem::action("Eliminar", RemoveSpace),
                    MenuItem::separator(),
                    MenuItem::action("Siguiente", NextSpace),
                    MenuItem::action("Anterior", PreviousSpace),
                ]),
                Menu::new("Ventana").items([
                    MenuItem::action("Mostrar u ocultar la barra", ToggleSidebar),
                    MenuItem::separator(),
                    MenuItem::action("Aumentar letra", ZoomIn),
                    MenuItem::action("Reducir letra", ZoomOut),
                    MenuItem::action("Tamaño normal", ZoomReset),
                    MenuItem::separator(),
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
                    title: Some("Rusterm".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.), px(11.))),
                }),
                window_background,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| {
                    let (workspace, store) = Store::open(config_directory().join("state.toml"), cx);
                    let launch = launch_directory();
                    let shell = Rc::new(move |cwd: Option<&Path>| {
                        shell_options(cwd.or(launch.as_deref()), integration.as_deref())
                    });
                    let view = MainView::new(workspace, store, shell, window, cx);
                    if !problems.is_empty() {
                        view.report_config_error(&problems.join("\n"), window, cx);
                    }
                    view
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Atajos que se pueden cambiar en `[keys]` de `config.toml`.
pub const SHORTCUTS: [(&str, &str); 14] = [
    ("new_terminal", "cmd-t"),
    ("close_terminal", "cmd-w"),
    ("rename_terminal", "cmd-r"),
    ("find", "cmd-f"),
    ("find_older", "cmd-g"),
    ("find_newer", "cmd-shift-g"),
    ("toggle_pin", "cmd-d"),
    ("toggle_sidebar", "cmd-s"),
    ("split_right", "cmd-alt-d"),
    ("split_down", "cmd-alt-shift-d"),
    ("next_pane", "cmd-shift-right"),
    ("previous_pane", "cmd-shift-left"),
    ("next_space", "cmd-alt-right"),
    ("previous_space", "cmd-alt-left"),
];

fn shortcut_action(name: &str) -> Option<Box<dyn Action>> {
    Some(match name {
        "new_terminal" => Box::new(NewTerminal),
        "close_terminal" => Box::new(CloseTerminal),
        "rename_terminal" => Box::new(RenameTerminal),
        "find" => Box::new(Find),
        "find_older" => Box::new(FindOlder),
        "find_newer" => Box::new(FindNewer),
        "toggle_pin" => Box::new(TogglePin),
        "toggle_sidebar" => Box::new(ToggleSidebar),
        "split_right" => Box::new(SplitRight),
        "split_down" => Box::new(SplitDown),
        "next_pane" => Box::new(NextPane),
        "previous_pane" => Box::new(PreviousPane),
        "next_space" => Box::new(NextSpace),
        "previous_space" => Box::new(PreviousSpace),
        _ => return None,
    })
}

/// Registra los atajos. Los que no se entienden se quedan como estaban y se devuelven en el error.
pub fn bind_keys(config: &Config, cx: &mut App) -> anyhow::Result<()> {
    const NUMBERS: [&str; 9] = [
        "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
    ];
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        // La tecla cambia según la distribución: en la española `+` no necesita Mayús.
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
    ]);
    cx.bind_keys(
        NUMBERS
            .iter()
            .enumerate()
            .map(|(index, keys)| KeyBinding::new(keys, ActivateTab(index), None)),
    );

    let mut mistakes: Vec<String> = config
        .keys
        .keys()
        .filter(|name| shortcut_action(name).is_none())
        .map(|name| format!("no existe la acción \"{name}\""))
        .collect();
    for (name, default) in SHORTCUTS {
        let load = |keys: &str, cx: &App| {
            let action = shortcut_action(name)?;
            KeyBinding::load(keys, action, None, false, None, cx).ok()
        };
        let chosen = config.keys.get(name);
        let binding = chosen.and_then(|keys| load(keys, cx));
        if let Some(keys) = chosen
            && binding.is_none()
        {
            mistakes.push(format!("no se entiende el atajo \"{keys}\" de {name}"));
        }
        cx.bind_keys(binding.or_else(|| load(default, cx)));
    }
    anyhow::ensure!(mistakes.is_empty(), "[keys]: {}", mistakes.join("; "));
    Ok(())
}

/// `~/.config/rusterm`, para el estado y la configuración.
fn config_directory() -> PathBuf {
    config_root().join("rusterm")
}

fn config_root() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.unwrap_or_default().join(".config")
}

/// La app se llamó `rust-term`: traslada su carpeta para no perder Espacios ni configuración.
/// Si ya hay una con el nombre nuevo, no toca nada.
fn migrate_config(root: &Path) {
    let (old, new) = (root.join("rust-term"), root.join("rusterm"));
    if !old.is_dir() || new.exists() {
        return;
    }
    if let Err(error) = fs::rename(&old, &new) {
        log::error!("no se pudo trasladar {}: {error}", old.display());
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn wrong_shortcuts_are_reported_and_the_rest_still_apply(cx: &mut TestAppContext) {
        let config = Config {
            keys: [
                ("new_terminal", "cmd-n"),
                ("nada", "cmd-x"),
                ("toggle_pin", "foo-bar"),
            ]
            .map(|(name, keys)| (name.to_owned(), keys.to_owned()))
            .into(),
            ..Default::default()
        };
        cx.update(|cx| {
            let error = bind_keys(&config, cx).unwrap_err().to_string();
            assert!(
                error.contains("nada") && error.contains("toggle_pin"),
                "{error}"
            );
            let keys = |action: &dyn Action| -> Vec<String> {
                let keymap = cx.key_bindings();
                let keymap = keymap.borrow();
                keymap
                    .bindings_for_action(action)
                    .map(|binding| format!("{:?}", binding.keystrokes()[0].inner().key))
                    .collect()
            };
            assert_eq!(keys(&NewTerminal), ["\"n\""]);
            assert_eq!(keys(&TogglePin), ["\"d\""]);
        });
        cx.update(|cx| assert!(bind_keys(&Config::default(), cx).is_ok()));
    }

    #[test]
    fn the_old_folder_moves_once_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("rusterm-{}-traslado", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        migrate_config(&root);
        assert!(!root.exists(), "sin carpeta antigua no se crea nada");

        fs::create_dir_all(root.join("rust-term")).unwrap();
        fs::write(root.join("rust-term/state.toml"), "a").unwrap();
        migrate_config(&root);
        assert_eq!(
            fs::read_to_string(root.join("rusterm/state.toml")).unwrap(),
            "a"
        );
        assert!(!root.join("rust-term").exists());

        fs::create_dir_all(root.join("rust-term")).unwrap();
        fs::write(root.join("rust-term/state.toml"), "b").unwrap();
        migrate_config(&root);
        assert_eq!(
            fs::read_to_string(root.join("rusterm/state.toml")).unwrap(),
            "a"
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
