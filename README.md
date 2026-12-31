# rust-term

Terminal nativo para macOS, rápido y sin adornos. Rust, [GPUI](https://gpui.rs) y Metal.

```bash
cargo run --release
```

Requiere Rust estable, Xcode y `xcodebuild -downloadComponent MetalToolchain`. Sin este último: `--features runtime-shaders`.

| Atajo | Acción |
|---|---|
| `Cmd+T` / `Cmd+W` | Abrir / cerrar terminal |
| `Cmd+1..9` | Ir a un pin o sesión |
| `Cmd+D` | Fijar o soltar la terminal |
| `Cmd+S` | Mostrar u ocultar la barra; oculta, se abre desde el borde izquierdo |
| `Cmd+Opt+←/→` | Cambiar de Espacio |
| `→` / `Opt+→` / `Esc` | Aceptar la sugerencia gris / una palabra / descartarla |
| `Cmd+clic` | Abrir una URL o un archivo en el editor |

Las sugerencias salen del historial del directorio y del proyecto: Cargo, npm/pnpm/bun, .NET, Compose, Make, Git y [definiciones propias](assets/completions). Aceptar una nunca la ejecuta.

La configuración es opcional: [ejemplo completo](docs/config.example.toml).

JetBrains Mono se distribuye con su licencia [OFL](assets/fonts/OFL.txt).
