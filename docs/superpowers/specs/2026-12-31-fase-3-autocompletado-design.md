# Fase 3: sugerencias en gris según el proyecto

**Estado: aprobado el 2026-12-31** (el autor pidió seguir sin revisiones intermedias). Desarrolla `src/autocomplete/` de la especificación original.

## Qué sabe el terminal de la línea que se escribe
- **zsh (automático):** la app arranca zsh con `ZDOTDIR` apuntando a `~/.config/rust-term/shell/`. Ese `.zshenv` restaura `ZDOTDIR`, carga los archivos del usuario y añade hooks. Emite OSC 133 A/C/D y una secuencia propia, `OSC 6973;clave;final;texto`, con la línea exacta antes de cada repintado. La clave es aleatoria por sesión: la salida de un programa no puede hacerse pasar por lo que escribe el usuario.
- **Otros shells que emitan OSC 133 B:** se lee la grilla desde la marca hasta el cursor. Si zsh está integrado este camino no se usa, para no sugerir comandos locales dentro de un `ssh`.

## Comportamiento
- El texto gris solo aparece con el cursor al final de la línea, y se recorta donde haya algo escrito (prompt derecho, `zsh-autosuggestions`).
- `→` acepta todo; `Opt+→`, la siguiente palabra; `Esc` lo descarta hasta que cambie la línea. `Tab` no se toca. Aceptar nunca ejecuta.
- Prioridad: historial del directorio, lo específico del proyecto, comandos habituales.
- El historial vive en memoria. No guarda órdenes que empiecen por espacio ni las que no existen (código 127).
- Un nombre con caracteres especiales (rama, script) se entrecomilla.

## Escaneo
Cada provider lee en segundo plano y anota los archivos y carpetas que ha mirado. El resultado se reutiliza mientras no cambie ninguna fecha. Se comprueba al cambiar de directorio y al empezar cada línea.
**Desviación:** no se usa `notify`. Comprobar las fechas al empezar a escribir detecta los mismos cambios sin vigilantes ni otra dependencia.

Los manifiestos se buscan hacia arriba hasta la raíz del repositorio o la carpeta personal. Git se lee de `.git` sin lanzar procesos.

## Definiciones propias
`~/.config/rust-term/completions/*.toml`, con el formato de `assets/completions/`. Un archivo del usuario sustituye al incluido con el mismo nombre.

## Casos a vigilar
Archivo enorme o roto; `package.json` sin lockfile; worktree de git; rama con caracteres de shell; texto a la derecha del cursor; `Esc` con la sugerencia visible; otra sesión en otro directorio.
