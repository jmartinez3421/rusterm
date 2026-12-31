# Fase 1: core terminal. Plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** una ventana macOS con traffic lights integrados y una sesión `zsh` real, usable a diario y muy rápida.

**Architecture:** un hilo de PTY propio alimenta `Term` y avisa a la UI con un único aviso pendiente por frame. El `Element` copia un snapshot con el lock tomado, lo suelta y pinta. Teclado, OSC y snapshot son funciones puras.

**Tech Stack:** Rust 2024, gpui / gpui_platform 0.3.0, alacritty_terminal 0.26.0, polling 3.

**Spec:** `docs/superpowers/specs/2026-12-31-fase-1-core-terminal-design.md`

## Global Constraints

- `Cargo.toml`: el del spec, sin dependencias añadidas.
- Sin `use gpui::*` en módulos con tests. Sin `unwrap()` sobre E/S. `unsafe` solo FFI, con `SAFETY`.
- Nada bloqueante en el hilo de UI: tampoco lanzar el shell.
- Fuera de alcance: sidebar, CWD, ghost text, Cmd+Click, `config.toml`.
- Cierre de cada tarea: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, commit.

## Review Focus

1. Teclado español: `Option` escribe `@ # [ ] { } |` y las teclas muertas componen `á`; nunca se tratan como Meta (Tarea 2).
2. Pegar texto con saltos o con `ESC[201~` dentro: no ejecuta nada fuera del pegado (Tarea 2).
3. Salida masiva (`yes`): la entrada sigue llegando y `Ctrl+C` corta (Tarea 4).
4. OSC partida entre dos lecturas: se detecta una vez (Tarea 3).
5. Ventana diminuta, shell inexistente o `exit`: ni pánico ni ventana colgada (Tareas 4 y 5).

---

### Task 1: Proyecto y ventana

**Files:** Create `Cargo.toml`, `.gitignore`, `src/main.rs`, `src/app.rs`, `src/theme.rs`, `assets/fonts/` (JetBrains Mono Regular, Bold, Italic, BoldItalic y `OFL.txt`).

**Interfaces (Produces):**
- `app::run()`: carga fuentes, menús (`Quit`, `CloseWindow`, `Minimize`, `Copy`, `Paste`, `SelectAll`), atajos y ventana.
- `theme::BACKGROUND`, `FOREGROUND`, `CURSOR`, `SELECTION: Rgb`; `theme::palette(index: usize) -> Rgb`; `theme::resolve(color: Color, overrides: &Colors) -> Rgb`; `theme::dim(Rgb) -> Rgb`; `theme::hsla(Rgb) -> Hsla`.

- [ ] Test `palette_follows_xterm_256`: `palette(16)=(0,0,0)`, `palette(196)=(255,0,0)`, `palette(231)=(255,255,255)`, `palette(232)=(8,8,8)`, `palette(255)=(238,238,238)`.
- [ ] Test `resolve_prefers_program_overrides`: con `Colors[1]=Some(x)`, `resolve(Named(Red))` devuelve `x`.
- [ ] Implementar. Ventana 960x600, mínimo 320x200, `appears_transparent`, traffic lights en (12, 11), franja superior de 36px.
- [ ] `cargo run`: se ve la ventana con Metal compilado (sin `runtime-shaders`).

### Task 2: Entrada (`src/terminal/input.rs`)

**Interfaces (Produces):**
- `struct Mods { shift, alt, ctrl, cmd: bool }`
- `key_bytes(key: &str, mods: Mods, mode: TermMode) -> Option<Vec<u8>>`: `None` significa "es texto, que lo entregue el IME".
- `paste_bytes(text: &str, mode: TermMode) -> Vec<u8>`
- `mouse_report(button: u8, pressed: bool, mods: Mods, col: usize, line: usize, mode: TermMode) -> Option<Vec<u8>>`
- `scroll_action(lines: i32, mods: Mods, col: usize, line: usize, mode: TermMode) -> ScrollAction { Display(i32), Write(Vec<u8>) }`

- [ ] Tests con estos valores: `up` = `ESC[A`, con `APP_CURSOR` = `ESC O A`, con shift = `ESC[1;2A`; `enter` = `\r`; `shift-tab` = `ESC[Z`; `backspace` = `0x7f`; `alt-backspace` = `ESC 0x7f`; `ctrl-c` = `0x03`; `ctrl-space` = `0x00`; `delete` = `ESC[3~`; `f1` = `ESC O P`; `f5` = `ESC[15~`.
- [ ] Tests de edición macOS: fuera de `ALT_SCREEN`, `alt-left` = `ESC b`, `alt-right` = `ESC f`; dentro, `ESC[1;3D`. `cmd-left` = `0x01`, `cmd-right` = `0x05`, `cmd-backspace` = `0x15`.
- [ ] Test `option_characters_are_text`: `alt-2`, `alt-e` y `a` devuelven `None`.
- [ ] Tests de pegado: `"a\r\nb\n"` = `a\rb\r`; con `BRACKETED_PASTE` se envuelve en `ESC[200~`/`ESC[201~` y se eliminan los `ESC` del contenido.
- [ ] Tests de ratón: SGR `ESC[<0;3;5M` y `m` al soltar; formato clásico; clásico fuera de rango = `None`. Rueda: historial, flechas en `ALT_SCREEN`, botones 64/65 con ratón activo.
- [ ] Ver fallar, implementar, ver pasar.

### Task 3: OSC (`osc.rs`) y snapshot (`snapshot.rs`)

**Interfaces (Produces):**
- `enum OscMark { Cwd(PathBuf), PromptStart, CommandStart, OutputStart, CommandEnd(Option<i32>) }`
- `OscScanner::next_mark(&mut self, bytes: &[u8]) -> Option<(usize, OscMark)>`: el entero es la longitud consumida, terminador incluido.
- `snapshot<T>(term: &Term<T>, focused: bool) -> Snapshot { rows: Vec<Row>, cursor: Option<Cursor> }`; `Row { runs: Vec<Run>, fills: Vec<Fill> }`; `Run { col, cells, text, fg, style }`; `Fill { col, cells, color }`.

- [ ] Tests OSC: terminador BEL y `ESC \`; `133;D;1` = `CommandEnd(Some(1))`; OSC 7 con `%20`; partida byte a byte da una sola marca; OSC de más de 4096 bytes se descarta y la siguiente se detecta; OSC 0 se ignora.
- [ ] Tests snapshot: mismo estilo = un run; cambio de color parte el run; `日` es un run de 2 celdas; carácter combinado en su propio run; `INVERSE` intercambia colores; la selección genera un `Fill`; cursor de bloque enfocado invierte su celda; oculto con `ESC[?25l` o fuera de vista al hacer scroll.
- [ ] Ver fallar, implementar, ver pasar.

### Task 4: Hilo de PTY y sesión (`pty_loop.rs`, `pty_session.rs`)

**Interfaces (Produces):**
- `enum Msg { Input(Cow<'static, [u8]>), Resize(WindowSize), Shutdown }`; `PtyHandle::send(&self, Msg)`.
- `enum PtyEvent { Wakeup, Term(Event), Mark { mark: OscMark, cursor: Point }, Exited, Failed(String) }`
- `PtySession::new(cx) -> Self`; `set_size(WindowSize)`: la primera llamada lanza el shell; `write(bytes)`; `term()`; `take_frame()`: baja la marca de aviso pendiente antes de bloquear `Term`.
- `EventEmitter<SessionEvent>`: `Exited`, `Failed(String)`, `TitleChanged`, `Bell`.

El hilo lanza el shell, lee como máximo 64 KiB por turno con `Term` bloqueado y atiende la cola de entrada entre turnos. `PtyWrite` vuelve directo al hilo sin pasar por la UI.

- [ ] Tests con shell real: `printf hola` aparece en la grilla y llega `Exited`; entrada escrita a `cat` vuelve; `resize` se refleja en `stty size`; `yes` se corta con `0x03` en menos de 5 s; mil lecturas sin pintar dan un solo `Wakeup`; shell inexistente da `Failed`; una marca OSC 133 trae la posición del cursor.
- [ ] Ver fallar, implementar, ver pasar.

### Task 5: Vista y pintado (`terminal_view.rs`, `terminal_element.rs`)

**Interfaces:** consume todo lo anterior. Produces `TerminalView::new(window, cx) -> Self`, `grid_size(bounds, cell) -> (cols, lines)` con mínimo (2, 1).

- [ ] Test `grid_size_never_collapses`: tamaño 0 da (2, 1); test `cell_at_clamps_to_grid`.
- [ ] Pintado: fondo, `Fill`, cursor, runs con `shape_line(.., Some(cell_width))`, texto del IME subrayado. Ligaduras desactivadas. Alto de línea = ascent + descent redondeado, para que los marcos de `htop` no tengan huecos.
- [ ] Teclado por `key_down` + `EntityInputHandler`; ratón: clic, doble (palabra), triple (línea), arrastre, `shift` salta el modo ratón; `Cmd+C/V/A`; foco `ESC[I`/`ESC[O`; `shift-pageup/pagedown`.
- [ ] `Exited` cierra la ventana; `Failed` muestra el mensaje en la ventana.

### Task 6: Verificación en el Mac

- [ ] `zsh`, `vim` y `htop`: color, selección, copiar/pegar, redimensionado, con capturas.
- [ ] Teclas muertas y `Option` con distribución española.
- [ ] `cargo build --release`; medir `cat` de un archivo grande y CPU en reposo.
- [ ] Actualizar el estado en `CLAUDE.md` con lo verificado y lo que no.
