<div align="center">

<img src="docs/images/icono.png" width="128" alt="Icono de Rusterm">

# Rusterm

**El terminal para macOS que se organiza como tu navegador.**

Rápido, nativo y sin nada que configurar.

[**⬇︎ Descargar para macOS**](https://github.com/jmartinez3421/rusterm/releases/latest/download/Rusterm.dmg)

Gratis y de código abierto · 5 MB · Apple Silicon

[Funciones](#funciones) · [Instalación](#instalación) · [Atajos](#atajos) · [Configuración](#configuración) · [Novedades](#novedades) · [Tecnología](#tecnología)

</div>

![Rusterm con dos terminales a la vez y la barra lateral](docs/images/principal.png)

## Funciones

### Sugiere el comando que ibas a escribir

Rusterm mira en qué proyecto estás y completa en gris lo que falta: tus scripts, tus ramas, tus servicios y lo que ya has ejecutado en esa carpeta. `→` lo acepta. Nunca abre menús ni ejecuta nada por su cuenta.

Entiende Cargo, npm, pnpm, bun, .NET, Docker Compose, Make y Git, y puedes [añadir los tuyos](assets/completions).

![Sugerencia en gris a la derecha del cursor](docs/images/sugerencias.png)

### Divide la ventana arrastrando

Lleva cualquier terminal de la barra al contenido y suéltala en el lado que quieras, como en Arc. Hasta cuatro a la vez, con el tamaño que elijas.

![Una terminal arrastrada a la mitad derecha de la ventana](docs/images/dividir.png)

### Del error al editor en un clic

`Cmd+clic` en una ruta abre el archivo en su línea. Reconoce los errores de Rust, Node, Python y .NET, y también las direcciones web. Funciona con Zed, Cursor, VS Code, WebStorm o el editor que configures.

![Ruta de un error de compilación subrayada](docs/images/enlaces.png)

### Cada cosa en su Espacio

Separa trabajo, casa y experimentos en Espacios, y cambia entre ellos deslizando dos dedos. Fija las terminales que usas a diario. Cada una muestra el icono de su proyecto, o el que tú elijas.

![Barra lateral con el selector de iconos abierto](docs/images/iconos.png)

### Encuentra lo que pasó

<table>
<tr>
<td width="50%"><img src="docs/images/busqueda.png" alt="Búsqueda con las coincidencias resaltadas"></td>
<td width="50%"><img src="docs/images/ordenes.png" alt="Una orden señalada junto a su salida"></td>
</tr>
<tr>
<td><b>Busca</b> en todo el historial con <code>Cmd+F</code>.</td>
<td><b>Salta de orden en orden</b> con <code>Cmd+↑/↓</code> y copia solo su salida.</td>
</tr>
</table>

### Y además

- **Siempre sabes qué ejecutaste.** Cada orden se distingue de su salida y se queda fija arriba mientras la recorres.
- **Sabe cuándo ha terminado.** Un anillo indica que una orden sigue en marcha; un punto verde o rojo, cómo acabó. Si tarda y estás en otra app, te avisa con una notificación.
- **Todo sigue donde lo dejaste.** Espacios, terminales, nombres, carpetas y divisiones vuelven al abrirla.
- **No cierra por accidente.** Pregunta antes de detener algo que está en marcha.
- **Pensado para el teclado español.** `@`, `#`, `{` y los acentos funcionan como en el resto del Mac.
- **Barra que se aparta.** Ocúltala con `Cmd+S` y acércate al borde izquierdo cuando la necesites.

## Instalación

1. Descarga [**Rusterm.dmg**](https://github.com/jmartinez3421/rusterm/releases/latest/download/Rusterm.dmg) y ábrelo.
2. Arrastra Rusterm a la carpeta Aplicaciones.
3. Ábrela. **La primera vez, macOS la bloqueará**, porque no está firmada con una cuenta de desarrollador de Apple. Para permitirla, ve a **Ajustes del Sistema → Privacidad y seguridad**, baja hasta el aviso de Rusterm y pulsa **Abrir igualmente**.

Necesita un Mac con Apple Silicon. Está probada en macOS 27.

Las sugerencias, el estado y los saltos entre órdenes funcionan con `zsh`, el shell de macOS, sin tocar tus archivos. Con otros shells, Rusterm es un terminal normal, salvo que emitan las marcas OSC 133.

## Atajos

| Terminales | |
|---|---|
| `Cmd+T` / `Cmd+W` | Abrir / cerrar |
| `Cmd+1..9` | Ir a una fila de la barra |
| `Cmd+D` | Fijar o soltar |
| `Cmd+R` o doble clic | Renombrar |
| Clic en el icono | Cambiarlo por otro o por un emoji |

| Paneles y Espacios | |
|---|---|
| `Cmd+Opt+D` / `Cmd+Opt+Mayús+D` | Dividir a la derecha / hacia abajo |
| `Cmd+Mayús+←/→` | Cambiar de panel |
| `Cmd+Opt+←/→` o scroll horizontal | Cambiar de Espacio |
| `Cmd+S` | Mostrar u ocultar la barra |

| Escribir y buscar | |
|---|---|
| `→` / `Opt+→` / `Esc` | Aceptar la sugerencia / solo una palabra / descartarla |
| `Cmd+F`, `Cmd+G` / `Cmd+Mayús+G` | Buscar; coincidencia anterior / siguiente |
| `Cmd+↑/↓` o las flechas de arriba a la derecha | Orden anterior / siguiente |
| `Cmd+Mayús+C` | Copiar la salida de una orden |
| `Cmd+clic` | Abrir una ruta o una dirección web |
| `Cmd +` / `Cmd -` / `Cmd 0` | Tamaño de letra |

## Configuración

No hace falta ninguna. Si quieres cambiar la letra, los colores, el editor o los atajos, crea `~/.config/rusterm/config.toml`. Los cambios se aplican al guardar.

```toml
editor = "webstorm --line {line} {file}"

[font]
size = 14.0

[background]
opacity = 0.9
```

[Todas las opciones](docs/config.example.toml)

## Novedades

### 0.2.2 · 31 de diciembre de 2026

- Lo que escribes se distingue por el color de la letra, en azul claro, en lugar de por un fondo.

### 0.2.1 · 31 de diciembre de 2026

- La franja de cada orden es simétrica: lleva una fila en blanco encima y otra debajo.

### 0.2.0 · 31 de diciembre de 2026

- **Cada orden se distingue de su salida**, con una franja de fondo y una línea que la separa de la anterior.
- **La orden se queda fija arriba** mientras subes por su salida. Un clic en ella lleva a su principio.
- **Botones para moverte:** flechas para ir de una orden a otra y otro para volver al final.
- `Cmd+↑/↓` parte de lo que estás viendo si has subido a mano.
- **Rusterm puede ser tu terminal predeterminada:** abre ejecutables, archivos `.command` y carpetas desde Finder.
- Corregido: tras `Ctrl+L`, `Cmd+↑` se saltaba la orden siguiente.

Al actualizar se conservan tus Espacios, terminales fijadas y configuración: están en `~/.config/rusterm`, fuera de la app.

### 0.1.0 · 31 de diciembre de 2026

- Primera versión pública.

## Tecnología

Rusterm está escrito en **Rust** y pinta directamente con la tarjeta gráfica. No lleva un navegador dentro.

| | |
|---|---|
| Interfaz | [GPUI](https://gpui.rs), la biblioteca del editor Zed, sobre Metal |
| Emulación | [alacritty_terminal](https://github.com/alacritty/alacritty), el motor de Alacritty |
| En reposo | Sin consumo de CPU apreciable y unos 90 MB de memoria |
| Privacidad | Sin cuentas ni telemetría. El historial de sugerencias vive en memoria y se borra al salir |

<details>
<summary><b>Compilarlo tú</b></summary>

Necesitas Rust estable, Xcode y su compilador de Metal:

```bash
xcodebuild -downloadComponent MetalToolchain
git clone https://github.com/jmartinez3421/rusterm.git
cd rusterm
scripts/bundle.sh
```

El resultado queda en `target/bundle/`. Para desarrollar basta `cargo run --release`, aunque así macOS no muestra las notificaciones.

La arquitectura y las decisiones están en [CLAUDE.md](CLAUDE.md) y en [docs/superpowers/specs](docs/superpowers/specs).

</details>

## Licencia y créditos

Rusterm se distribuye con licencia [MIT](LICENSE): puedes usarlo, modificarlo y compartirlo citando su origen.

Letra [JetBrains Mono](https://www.jetbrains.com/lp/mono/) ([OFL](assets/fonts/OFL.txt)). Iconos de [Lucide](https://lucide.dev) ([ISC](assets/icons/LICENSE)) y [Simple Icons](https://simpleicons.org) ([CC0](assets/icons/LICENSE-simple-icons.md)); las marcas son de sus dueños. La app incluye los avisos de licencia de todas las bibliotecas que usa.
