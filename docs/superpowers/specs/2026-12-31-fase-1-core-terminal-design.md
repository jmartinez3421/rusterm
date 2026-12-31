# Fase 1: ventana, PTY y grilla

**Estado: propuesto, pendiente de aprobación.** Arquitectura, trampas de API y reglas: ver `CLAUDE.md`.

## Objetivo
Una ventana macOS con traffic lights integrados y una sesión `zsh` real, usable a diario y muy rápida.

Incluye: input de teclado completo, colores ANSI, selección, copiar/pegar, OSC 52, scroll, redimensionado, IME.
No incluye: sidebar (Fase 2), CWD y ghost text (Fase 3), Cmd+Click y `config.toml` (Fase 4).

## Lectura del PTY
| Opción | Ventaja | Problema |
|---|---|---|
| **Bucle propio sobre `alacritty_terminal::tty` (propuesta)** | Conoce la posición del cursor en cada marca OSC 133 | Hay que escribir y probar el bucle |
| `EventLoop` de Alacritty, espiando los bytes | Menos código | Ve la marca antes de procesarla: no conoce el cursor |
| `portable-pty` | API sencilla | Otra dependencia y no aporta nada para OSC |

## Decisiones propuestas
- Nombre `rust-term`; configuración en `~/.config/rust-term/`.
- JetBrains Mono incluida en el binario; Menlo como alternativa (SF Mono no está disponible para otras apps por defecto).
- Archivos: `main.rs`, `app.rs`, `theme.rs` y `terminal/{pty_session,pty_loop,osc,snapshot,terminal_view,terminal_element,input}.rs`.
- `osc`, `snapshot` e `input` son lógica pura con tests sin GPU.

## Cargo.toml
Comprobado en un proyecto desechable: compila y abre ventana en Linux; pasa `cargo check` para `aarch64-apple-darwin` con los shaders sustituidos por un archivo vacío. Falta compilarlo en un Mac.

```toml
[package]
name = "rust-term"
version = "0.1.0"
edition = "2024"
rust-version = "1.95"
publish = false

[features]
runtime-shaders = ["gpui_platform/runtime_shaders"]

[dependencies]
gpui = { version = "0.3.0", default-features = false, features = ["font-kit"] }
gpui_platform = { version = "0.3.0", default-features = false, features = ["font-kit"] }
alacritty_terminal = { version = "0.26.0", default-features = false }
anyhow = "1"
async-channel = "2"
env_logger = "0.11"
libc = "0.2"
log = "0.4"
polling = "3"

[target.'cfg(target_os = "linux")'.dependencies]
gpui_platform = { version = "0.3.0", default-features = false, features = ["x11", "wayland"] }

[dev-dependencies]
gpui = { version = "0.3.0", default-features = false, features = ["test-support"] }

[profile.dev.package."*"]
opt-level = 2

[profile.release]
lto = "thin"
codegen-units = 1
panic = "abort"
strip = "symbols"
```

## Criterio de cierre
- `zsh`, `vim` y `htop` funcionan con color, selección, copiar/pegar y redimensionado, probados en un Mac.
- Pasan `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` y `cargo check`.

## Primer paso en el Mac
Comprobar `rustc -V`, `xcode-select -p` y `xcrun -f metal`. Si falta `metal`, usar `--features runtime-shaders`.
