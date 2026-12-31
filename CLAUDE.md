# Rusterm

Emulador de terminal nativo para macOS en Rust + GPUI. Prioridades, en orden: velocidad, minimalismo, cero configuración.
Se construye por fases; no se empieza una sin cerrar la anterior.

**Estado:** las cuatro fases de `docs/superpowers/specs/2026-12-31-especificacion-original.md` están implementadas. Cada fase tiene su diseño en la misma carpeta, con las desviaciones anotadas.

## Versiones base (crates.io, comprobadas el 2026-12-31)

| Crate | Versión | Notas |
|---|---|---|
| `gpui` | 0.3.0 | Crate oficial (`zed-industries/gpui`). Pre-1.0: rompe API entre versiones menores |
| `gpui_platform` | 0.3.0 | Backend por plataforma. Desde 0.3 es obligatorio para arrancar la app |
| `alacritty_terminal` | 0.26.0 | `Term`, `Grid`, selección, `tty`. Reexporta `vte` 0.15 |
| `notify` | 9.0 | Solo para `config.toml`. Los proyectos se comprueban por fecha |
| `toml` / `serde_json` / `regex` | 1.2 / 1 / 1.13 | `serde_json` con `preserve_order`: los scripts salen en el orden del archivo |

Toolchain: Rust estable reciente (gpui 0.3 no garantiza MSRV y sigue a la última estable).

## Trampas verificadas (leer antes de tocar gpui o el PTY)

- **Muchos ejemplos de gpui en internet son de 0.2.** En 0.3 se arranca con `gpui_platform::application().run(..)`, y `cx.open_window(..)` devuelve un `Task<Result<WindowHandle>>`: usar `.detach_and_log_err(cx)` con `gpui::TaskExt` importado. Ante la duda, leer el código en `~/.cargo/registry/src/*/gpui-0.3.0/` y sus `examples/`.
- **No usar `use gpui::*`** en módulos con tests: importa `gpui::test`, oculta `#[test]` y da "recursion limit reached".
- **`alacritty_terminal` descarta OSC 7 y OSC 133** (`vte::ansi` los registra como "unhandled"). Por eso el bucle de PTY es propio y no `alacritty_terminal::event_loop::EventLoop`: hay que cortar el flujo justo en la marca para leer la posición del cursor en ese instante.
- **`libproc::pidcwd` no está implementado en macOS** (siempre devuelve `Err`). Usar `libc::proc_pidinfo` con `PROC_PIDVNODEPATHINFO`. No añadir `libproc`.
- **`shape_line(.., force_width)`** asigna una celda por glifo: los caracteres anchos (CJK, emoji) van en su propio run de dos celdas. Además tolera hasta 1px de desviación.
- **gpui deja activo el menú de acentos de macOS** al mantener una letra y no permite apagarlo desde `ElementInputHandler`. `TerminalView::on_key_down` envía él mismo las repeticiones.
- **`Option` no es Meta**: en teclado español escribe `@ # [ ] { } |`. `input::key_bytes` devuelve `None` para todo lo que sea texto y lo entrega el IME.
- **Una ventana tapada o en otro Space no se repinta.** Una captura en segundo plano puede ser antigua.
- **Las consultas de los programas (OSC 11, DA1) se contestan en `Listener`**, no en la UI: las respuestas deben salir en el orden pedido.
- **Abrir un PTY puede fallar con `os error -6`** (`EREDRIVEOPEN`, se escapa del kernel si se abren varios a la vez). `open_pty` reintenta; no quitarlo.
- **Todo proceso se lanza con `process::spawn_alone`.** Dos `Command::spawn` simultáneos en macOS pueden bloquear uno hasta que termine el otro (tubería heredada).
- **La integración de zsh usa `ZDOTDIR`.** Lo primero que hace el script es restaurarlo: si no, zsh no leería los archivos del usuario ni su historial.
- **Lo que llega por el PTY no es de fiar.** La línea en edición lleva una clave por sesión; las sugerencias nunca incluyen caracteres de control ni se ejecutan solas.
- **gpui no distingue la inercia del trackpad**: llega como `Moved` después de `Ended`. `Swipe` la ignora. Una rueda lateral solo envía `Moved`.
- **Al abrir el panel de emojis la ventana deja de estar activa**, y gpui lo comunica como pérdida de foco (`on_blur`).
- **Las notificaciones de macOS solo salen de un `.app`**: con `cargo run`, gpui las descarta sin error.
- **Las teclas que un campo de texto no usa suben hasta el terminal** que lo contiene. `TerminalView::on_key_down` comprueba que el foco es suyo.
- **Un número de línea no identifica nada a la larga:** con el historial lleno, `history_size` ya no crece aunque el texto se desplace. `commands.rs` marca las propias celdas con un bit libre de `Flags`.
- **`zsh` vuelve a pintar el prompt** con `Ctrl+L` o al cambiar el tamaño, y borra las marcas de sus celdas. Por eso `zshenv.zsh` mete OSC 133 A y B dentro de `PS1`, además de emitir A en `precmd`. Las filas en blanco entre órdenes también las escribe ese script: son filas reales de la grilla.
- **Compilar en macOS** necesita Xcode con el compilador `metal`. Desde Xcode 26 se instala aparte: `xcodebuild -downloadComponent MetalToolchain`. Sin él: `--features runtime-shaders` (compila los shaders al arrancar).

## Arquitectura

```
src/
  main.rs            arranque
  app.rs             ventana, acciones globales, atajos, menús
  main_view.rs       raíz: modelo + terminales vivas, barra flotante, estado y cierre
  opening.rs         ejecutables y carpetas que macOS pide abrir -> terminal nueva
  panes.rs           contenido: paneles, separadores y dónde soltar una terminal
  text_field.rs      campo de una línea, para renombrar y buscar
  theme.rs           paleta ANSI y colores de UI
  terminal/
    pty_session.rs   Entity de sesión: Term + PTY + ciclo de vida
    pty_loop.rs      hilo de E/S del PTY
    osc.rs           escáner de OSC 7 / 133 (puro)
    commands.rs      dónde empieza y acaba cada orden, marcado en las celdas; saltos y orden fija
    search.rs        búsqueda en la grilla y el historial, por trozos
    snapshot.rs      Grid -> filas y runs pintables (puro)
    terminal_view.rs foco, eventos, IME
    terminal_element.rs  Element de la grilla
    input.rs         teclas y ratón -> bytes xterm (puro)
    process.rs       directorio del programa en primer plano
  sidebar/
    workspace.rs     modelo de Espacios, pines y sesiones (puro)
    store.rs         ~/.config/rusterm/state.toml
    sidebar_view.rs  pintado, clics y arrastre
    icon.rs          iconos incluidos (assets/icons) y emojis
    icon_picker.rs   selector de iconos
    split.rs         paneles: un eje y una lista con pesos (puro)
    swipe.rs         scroll horizontal -> cambio de Espacio (puro)
  autocomplete/
    mod.rs           Engine: caché por fechas, historial y elección de la sugerencia
    project.rs       icono según el proyecto
    provider.rs      trait ContextProvider y Scan (toda lectura pasa por él y queda fechada)
    cargo, node, dotnet, docker, make, git, generic
  links/
    line.rs          une las filas partidas de la grilla
    detect.rs        URLs y rutas (puro, regex)
    resolve.rs       de texto a archivo existente
    editor.rs        plantillas y lanzamiento del editor
  config.rs          ~/.config/rusterm/config.toml, y el vigilante que lo aplica al guardarlo
assets/shell/zshenv.zsh   integración de zsh: OSC 133 y OSC 6973 (línea en edición)
assets/completions/       definiciones incluidas, mismo formato que las del usuario
scripts/bundle.sh         Rusterm.app y Rusterm.dmg en target/bundle/, con firma local y sin rutas
                          personales. El README enlaza a ese nombre en la última versión de GitHub
assets/app-icon/          icono de la app; tras tocar icon.svg, `scripts/app-icon.sh` rehace el .icns
```

Flujo: hilo del PTY (`polling`) -> `Processor::advance` sobre `Arc<FairMutex<Term>>` -> aviso por canal, coalescido -> `cx.notify()` -> el `Element` copia un snapshot con el lock tomado, lo suelta y pinta.

## Reglas

- Todo cambio de Espacios o pines pasa por `MainView::change_workspace`: lanza terminales, mueve el foco y guarda. Para cambiar de Espacio, `MainView::switch_space`: antes cierra lo que se esté editando, que pertenece al que se deja.
- Cerrar algo pasa por `MainView::request_close`, que pregunta si interrumpiría un programa. `close_tab` cierra sin preguntar.
- Todo el estado se guarda en `state.toml`. Al salir hay que llamar a `Store::flush`: después no queda segundo plano que escriba.
- Una terminal pertenece a una sección (pines o sesiones) y, aparte, puede estar en una división. `Space::rows` da las filas de la barra ya agrupadas.
- **Nada bloqueante en el hilo de UI**: ni disco, ni procesos, ni esperas. Los escaneos van en `cx.background_spawn`.
- **Push, no polling**: sin bytes nuevos no hay `notify`. Varias lecturas entre dos frames producen un solo `notify`.
- El lock de `Term` se mantiene lo mínimo: nunca durante shaping ni pintado.
- La lógica va en funciones puras, sin tipos de ventana, para probarla sin GPU.
- Lo específico de macOS va tras `#[cfg(target_os = "macos")]` y con alternativa en Linux, para que el proyecto compile y se pruebe en ambos.
- Autocompletado: solo ghost text inline. Nunca popups ni menús.
- Sin `unwrap()` sobre E/S o datos externos. `unsafe` solo para FFI, con comentario `SAFETY`.
- No añadir una dependencia antes de la fase que la necesita.

## Verificación

Los tests de `terminal_view.rs` abren una ventana de prueba de gpui con un programa real detrás: usarlos para teclado, ratón y portapapeles. Los de `main_view.rs` hacen lo mismo con la barra. Dependen de procesos reales: esperar siempre a un texto o estado, nunca suponer que ya ha llegado.

Antes de cada commit: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo check`.

En Linux (contenedor o CI) la app arranca con `xvfb-run` y Vulkan por software; paquetes: `xvfb mesa-vulkan-drivers libxkbcommon-dev libxkbcommon-x11-dev`. Sirve para lógica, layout y capturas.
**No sirve** para validar Metal, traffic lights, `Cmd`, IME, CWD nativo ni rendimiento: eso exige un Mac, y no se da por verificado sin haberlo probado ahí.
