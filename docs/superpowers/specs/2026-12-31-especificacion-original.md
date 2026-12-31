# Especificación original

Petición del autor del proyecto, tal cual. Manda sobre los diseños de cada fase.

Quiero construir desde cero un emulador de terminal nativo, ultrarrápido y minimalista para macOS escrito en Rust usando `gpui` (renderizado Metal). El objetivo es eliminar todo el bloat de los terminales modernos y quedarnos únicamente con velocidad extrema, una barra lateral estilo Arc Browser (con Espacios y Pines), autocompletado contextual en forma de ghost-text inline según el proyecto abierto, y Cmd+Click en rutas/errores.

Antes de escribir código de aplicación, inspecciona `crates.io` (o `cargo info`) para verificar las últimas versiones estables de `gpui` (el crate standalone oficial de gpui.rs) y `alacritty_terminal`, y guarda la arquitectura y convenciones en un archivo `CLAUDE.md` en la raíz.

---

## 1. Stack Tecnológico y Crates Base
- **UI & GPU Rendering:** `gpui` (standalone crate oficial, backend nativo macOS Metal, arquitectura basada en `Entity<T>`, `Render` y `Element` custom para la grilla).
- **Emulación VT100/ANSI y PTY:** `alacritty_terminal` (gestión de `Term`, `Grid`, VTE parser, scrollback, modos de cursor y selección) + su módulo `tty` nativo (o `portable-pty` si simplifica el ciclo de vida async en macOS).
- **Serialización y Config:** `serde`, `toml`, `serde_json` (para parsear tanto archivos de proyecto como el estado persistente de espacios/pines).
- **macOS & FS:** Detección rápida de CWD mediante OSC 7 con fallback nativo en macOS (`libproc` / `proc_pidinfo` sobre el PID del proceso hijo del PTY) + `notify` para invalidar caché si cambian los manifiestos del proyecto.
- **Regex / Parsing ligero:** `regex` (compilado una sola vez con `std::sync::LazyLock`) para detectar rutas `archivo:línea:columna` al hacer `Cmd+Click`.

---

## 2. Arquitectura de Módulos Propuesta
Estructura el proyecto de forma modular y desacoplada:
1. `src/main.rs` & `src/app.rs`: Inicialización de `gpui::Application`, ventana principal con `TitlebarOptions` estilo macOS moderno (traffic lights integrados en el sidebar), registro de acciones globales y atajos de teclado.
2. `src/terminal/`:
   - `pty_session.rs`: Wrapper sobre `alacritty_terminal::Term` y el PTY. Loop de lectura/escritura asíncrono (`cx.spawn`) push-based que solo despierta a GPUI (`cx.notify()`) cuando llegan bytes nuevos.
   - `terminal_element.rs`: Implementación de un `Element` a medida en GPUI para pintar la grilla a 120fps: batching de fondos contiguos, texto monoespaciado alineado a la celda, cursor, selección, subrayado en hover con `Cmd` pulsado y renderizado del **ghost text** en gris atenuado después del cursor.
   - `input.rs`: Traducción fiel de eventos de teclado/ratón de GPUI a secuencias de escape ANSI/xterm, soporte de portapapeles (`Cmd+C`, `Cmd+V`, OSC 52) y scroll suave.
3. `src/sidebar/` (Estilo Arc Browser):
   - `workspace.rs`: Modelo de **Espacios/Perfiles** (ej. "Trabajo", "Personal"). Cada espacio tiene un nombre, icono/color sutil, una sección superior de **Terminales Pinneadas** (persisten entre reinicios guardando su nombre, directorio base y comando opcional en `~/.config/<app>/state.toml`) y una sección inferior de **Sesiones Activas/Efímeras**.
   - `sidebar_view.rs`: Vista lateral limpia con cambio rápido entre Espacios (dots o tabs compactos abajo/arriba al estilo Arc), drag/click sencillo, botón/acción para pinnear/despinnear una sesión (`Cmd+D` o menú contextual ligero).
   - **Auto-ocultable:** Atajo `Cmd+S` para mostrar/ocultar el sidebar instantáneamente. Cuando esté oculto, mover el cursor al borde izquierdo de la ventana (zona de activación de ~6-8px con un ligero debounce de ~120ms para evitar aperturas accidentales) despliega el sidebar como overlay flotante suave, y se vuelve a recoger al salir del área del sidebar.
4. `src/autocomplete/` (Motor Contextual + Ghost Text Inline):
   - **Cómo capturar lo que escribe el usuario sin romper el shell:** Soporta integración ligera mediante secuencias OSC 133 (Prompt Start/Command Start/Command Executed) + tracking del buffer de línea actual cuando el cursor está en zona de input, con fallback limpio leyendo el texto de la fila actual del `Grid` desde el final del prompt hasta la columna del cursor.
   - **Cero intrusión:** NUNCA abras popups ni menús flotantes. Muestra únicamente **ghost text inline** (color gris con baja opacidad, ej. `#6e7681`) a la derecha del cursor cuando haya una sugerencia de alta confianza.
   - **Interacción:** `Flecha Derecha` (cuando el cursor está al final de la línea) o un atajo configurable (ej. `Opt+Flecha Derecha` / `Tab` si aplica sin romper el Tab nativo de zsh) inyecta el resto de la sugerencia directamente al PTY stdin. `Esc` o seguir escribiendo algo distinto descarta/recalcula al instante.
   - **Sistema de Providers Extensible (`ContextProvider` trait):** Escaneo asíncrono en background (cacheado por `PathBuf` + mtime del archivo) al cambiar el CWD de la sesión:
     - **Rust (`Cargo.toml`):** `cargo run`, `cargo test`, `cargo clippy`, `cargo build --release`, más binarios (`[[bin]]`), features y miembros del workspace detectados en `Cargo.toml`.
     - **JS/TS (`package.json` + lockfiles):** Detecta automáticamente si el proyecto usa `pnpm` (`pnpm-lock.yaml`), `bun` (`bun.lock` / `bun.lockb`) o `npm` (`package-lock.json`) y sugiere `<gestor> run <script>` o `<gestor> <script>` leyendo las claves reales de `"scripts"` en `package.json`.
     - **.NET (`*.sln`, `*.slnx`, `*.csproj`):** `dotnet build`, `dotnet run`, `dotnet test`, `dotnet watch`, `dotnet restore`, además de sugerir `--project <ruta>` con los `.csproj` encontrados.
     - **Docker / Compose / Make (`Dockerfile`, `compose.yaml` / `docker-compose.yml`, `Makefile`):** Extrae nombres reales de servicios de Compose (`docker compose up -d <servicio>`, `docker compose logs -f <servicio>`) y targets reales del `Makefile` (`make <target>`).
     - **Git (`.git`):** Ramas locales/remotas recientes (`git switch <rama>`, `git checkout <rama>`) y subcomandos habituales (`git status`, `git commit -m "`, `git pull`, `git push`).
     - **Motor Genérico Extensible (JSON/TOML):** Permite cargar definiciones declarativas de autocompletado desde `~/.config/<app>/completions/*.toml` (donde se define: archivo disparador ej. `justfile` o `pyproject.toml`, comando base y regla opcional de extracción de claves JSON/TOML o lista estática de subcomandos). Incluye un par de ejemplos por defecto.
     - Combina los candidatos del proyecto activo con un historial ligero en memoria de comandos ejecutados en ese mismo directorio/espacio (priorizando historial local reciente > scripts del proyecto > comandos estándar de la herramienta).
5. `src/links/` (`Cmd+Click` al Editor):
   - Al mantener pulsado `Cmd` y pasar el ratón sobre el terminal, detecta bajo el cursor URLs (`https://...`) y rutas de archivos con línea y columna opcionales: formatos estándar (`src/main.rs:42:10`), errores de Rust/Cargo (`--> src/app.rs:15:5`), stacktraces de Node/TS y formatos de MSBuild/.NET (`Program.cs(24,8)`).
   - Resuelve rutas relativas respecto al CWD actual de esa sesión de terminal y verifica que el archivo exista.
   - Al hacer `Cmd+Click`, abre URLs en el navegador por defecto y archivos directamente en el editor configurado en `config.toml` (soportando plantillas de comando para `zed`, `code -g {file}:{line}:{col}`, `cursor -g {file}:{line}:{col}`, o `$EDITOR`).

---

## 3. Estética y Experiencia de Usuario
- Tema oscuro minimalista nativo, tipografía monoespaciada limpia (`JetBrains Mono` o `SF Mono` por defecto con fallback de sistema), sin bordes innecesarios ni barras de herramientas recargadas.
- Archivo `~/.config/<app>/config.toml` sencillo (fuente, tamaño, comando del editor para `Cmd+Click`, opacidad/color de fondo, atajos clave) con valores por defecto impecables para que funcione sin configurar nada el primer día.
- Rendimiento como prioridad #1: cero bloqueos en el hilo de UI; todo escaneo de disco (`Cargo.toml`, `package.json`, `git branch`, `.csproj`) debe correr en tareas background y actualizar una tabla de sugerencias en memoria en menos de unos pocos milisegundos.

---

## 4. Plan de Ejecución Incremental (¡MUY IMPORTANTE!)
NO intentes generar todo el proyecto en un único paso gigante. Trabaja por fases verificables; al terminar cada fase, ejecuta `cargo check` y `cargo test` y corrige cualquier error de compilación con la API actual de `gpui` antes de avanzar a la siguiente:

- **Fase 1 — Core GPUI + PTY + Renderizado de Grilla:** Proyecto Cargo compilando, ventana macOS con traffic lights integrados, una sesión `zsh` real corriendo sobre `alacritty_terminal`, input de teclado completo, colores ANSI, selección/copiar/pegar y redimensionado fluido.
- **Fase 2 — Sidebar Estilo Arc + Espacios + Pines + Auto-hide:** Barra lateral izquierda con cambio de Espacios, lista de terminales pinneadas vs efímeras, persistencia en disco (`state.toml`), atajos `Cmd+T` (nueva terminal en espacio actual), `Cmd+W` (cerrar), `Cmd+1..9` (cambiar entre pines/sesiones), `Cmd+S` y hover en el borde izquierdo para auto-ocultar/mostrar.
- **Fase 3 — Tracking de CWD + Motor de Autocompletado Contextual + Ghost Text:** Detección de CWD (OSC 7 + fallback `libproc` macOS), escáner asíncrono de proyectos (Cargo, Node/npm/pnpm/bun, .NET, Docker/Compose, Makefile, Git + cargador genérico TOML/JSON), renderizado del ghost text inline en el `TerminalElement` y aceptación de la sugerencia.
- **Fase 4 — `Cmd+Click` Inteligente y Pulido Final:** Detección por regex en hover con `Cmd` (incluyendo formato `file:line:col` y formato .NET `file(line,col)`), apertura en el editor, `config.toml` y tests unitarios para los parsers de contexto y detector de rutas.

Empieza inspeccionando el entorno (versión de `rustc`, `cargo`, disponibilidad de Xcode/Metal SDK) y proponiendo el diseño exacto del `Cargo.toml` y la estructura de directorios para la Fase 1.
