# Fase 4: Cmd+clic y configuración

**Estado: aprobado el 2026-12-31** (el autor pidió seguir sin revisiones intermedias). Desarrolla `src/links/` y `config.toml` de la especificación original.

## Cmd+clic
- Con `Cmd` pulsado, lo que hay bajo el puntero se subraya si se puede abrir. El clic abre la URL en el navegador o el archivo en el editor. Tiene prioridad sobre la selección y sobre el modo ratón de los programas.
- Se reconocen: `https://`, enlaces OSC 8, `ruta:línea:columna`, `--> ruta:línea:columna`, `Program.cs(24,8)`, `(/ruta/x.js:10:5)`, `file:///…` y `"ruta con espacios", line 3`.
- Una ruta solo cuenta si el archivo existe. Se busca desde el directorio de la sesión hacia arriba hasta la raíz del repositorio (Cargo escribe rutas relativas al workspace) y sin el prefijo `a/` o `b/` de `git diff`.
- La detección es una función pura sobre la línea lógica, con sus ajustes de línea unidos. La comprobación en disco va en segundo plano.

## Editor
`editor` admite `{file}`, `{line}` y `{col}`, sin pasar por un shell. Sin `{file}` se añade `{file}:{line}:{col}`. Si falta la línea o la columna se quita su parte. Si empieza por `$EDITOR` o `$VISUAL` se abre en una terminal nueva.
Sin configurar: el primero instalado de Zed, Cursor, VS Code o WebStorm; si no hay ninguno, `open -t`, que nunca ejecuta el archivo.

## config.toml
`~/.config/rust-term/config.toml`, opcional y leído al arrancar. Un error (también una clave mal escrita) se avisa al abrir y se usan los valores por defecto. Ejemplo completo en `docs/config.example.toml`.
