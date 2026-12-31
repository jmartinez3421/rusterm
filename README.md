# Rusterm

Terminal nativo para macOS, rápido y sin adornos. Rust, [GPUI](https://gpui.rs) y Metal.

## Instalar

```bash
scripts/bundle.sh
```

Deja `Rusterm.app` y un `.dmg` en `target/bundle/`; abre el `.dmg` y arrastra la app a Aplicaciones. Para desarrollar basta `cargo run --release`, aunque así macOS no muestra las notificaciones.

Requiere Rust estable, Xcode y `xcodebuild -downloadComponent MetalToolchain`. Sin este último: `--features runtime-shaders`.

| Atajo | Acción |
|---|---|
| `Cmd+T` / `Cmd+W` | Abrir / cerrar terminal |
| `Cmd+1..9` | Ir a un pin o sesión |
| `Cmd+D` | Fijar o soltar la terminal |
| `Cmd+R`, doble clic | Renombrarla |
| `Cmd+F`, `Cmd+G` / `Cmd+Mayús+G` | Buscar en el historial; coincidencia anterior / siguiente |
| `Cmd+↑/↓` | Ir a la orden anterior / siguiente |
| `Cmd+Mayús+C` | Copiar la salida de la orden elegida, o de la última |
| `Cmd +` / `Cmd -` / `Cmd 0` | Tamaño de letra |
| Arrastrar una terminal al contenido | Dividir la ventana, hasta 4 paneles |
| `Cmd+Opt+D` / `Cmd+Opt+Mayús+D` | Dividir a la derecha / hacia abajo |
| `Cmd+Mayús+←/→` | Cambiar de panel |
| `Cmd+S` | Mostrar u ocultar la barra; oculta, se abre desde el borde izquierdo |
| `Cmd+Opt+←/→`, scroll horizontal | Cambiar de Espacio |
| Clic en un icono | Cambiarlo: uno de los incluidos o cualquier emoji |
| `→` / `Opt+→` / `Esc` | Aceptar la sugerencia gris / una palabra / descartarla |
| `Cmd+clic` | Abrir una URL o un archivo en el editor |

Las sugerencias salen del historial del directorio y del proyecto: Cargo, npm/pnpm/bun, .NET, Compose, Make, Git y [definiciones propias](assets/completions). Aceptar una nunca la ejecuta.

En la barra, un anillo indica que una orden sigue en marcha; un punto verde o rojo, que terminó bien o mal sin que la vieras.

Al cerrar se conserva todo menos los procesos: Espacios, terminales, nombres, carpetas y divisiones.

La configuración es opcional y se aplica al guardarla: [ejemplo completo](docs/config.example.toml).

JetBrains Mono se distribuye con su licencia [OFL](assets/fonts/OFL.txt); los iconos son de [Lucide](https://lucide.dev), con licencia [ISC](assets/icons/LICENSE), y de [Simple Icons](https://simpleicons.org), con licencia [CC0](assets/icons/LICENSE-simple-icons.md). Las marcas son de sus dueños.
