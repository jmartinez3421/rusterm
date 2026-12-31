# Fase 2: barra lateral, Espacios y pines

**Estado: aprobado el 2026-12-31** (el autor pidió seguir sin revisiones intermedias). Desarrolla la sección `src/sidebar/` de `2026-12-31-especificacion-original.md`.

## Comportamiento
| Acción | Resultado |
|---|---|
| `Cmd+T` | Terminal nueva en el Espacio actual, en el directorio de la activa |
| `Cmd+W`, `exit` | Cierra la terminal. Un pin se apaga pero sigue en la lista. Al cerrar la última terminal viva se cierra la ventana |
| `Cmd+1..9` | Activa la n-ésima fila: primero pines, luego sesiones. Un pin apagado arranca |
| `Cmd+D` | Fija o suelta la terminal activa. Al fijar guarda nombre y directorio |
| `Cmd+S` | Muestra u oculta la barra |
| `Cmd+Opt+←/→` | Espacio anterior o siguiente |
| Doble clic | Renombra una fila o el Espacio. `Intro` acepta, `Esc` cancela |
| Arrastrar una fila | Reordena; soltarla en la otra sección la fija o la suelta |
| Borde izquierdo (8px, 120ms) | Con la barra oculta, la abre flotando; se recoge al salir |

Crear, renombrar, recolorear y eliminar Espacios está en el menú nativo **Espacio**. Solo se elimina un Espacio vacío y nunca el último.

## Decisiones
- Los pines no arrancan al abrir la app: se lanzan al activarlos. El arranque no depende de cuántos haya.
- `command` de un pin se edita en `state.toml` y se escribe en el shell al arrancar, así el shell sigue vivo al terminar.
- El directorio actual se adelanta de la Fase 3, porque un pin necesita guardarlo: `tcgetpgrp` sobre el PTY y `proc_pidinfo`, como mucho 4 veces por segundo y solo si hay salida nueva.
- `state.toml` se escribe en segundo plano y de forma atómica. Si no se puede interpretar, se aparta como `state.toml.bak` y nunca se sobrescribe.
- Una terminal oculta sigue procesando su salida, pero no pinta ni despierta a la UI más de una vez.

## Archivos
`sidebar/workspace.rs` (modelo puro), `sidebar/store.rs` (TOML y disco), `sidebar/name_editor.rs` (campo de texto), `sidebar/sidebar_view.rs` (pintado), `main_view.rs` (raíz: terminales, acciones, barra flotante), `terminal/process.rs` (directorio por PID).

## Tareas
1. Modelo con tests: abrir, activar, cerrar, fijar, mover, Espacios.
2. Persistencia con tests: ida y vuelta, archivo roto, escritura atómica.
3. Directorio actual con test sobre un shell real.
4. Vista raíz y barra, con tests de ventana para cada fila de la tabla.
5. Verificación en el Mac, `CLAUDE.md` y commit.

## Casos a vigilar
Cerrar un pin activo; borrar el único Espacio; `state.toml` roto; puntero que cruza el borde sin pararse; seleccionar texto arrastrando hacia el borde; nombre vacío al renombrar.
