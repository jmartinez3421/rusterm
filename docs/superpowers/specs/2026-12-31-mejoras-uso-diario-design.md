# Uso diario, estado en la barra y ventana dividida

**Estado: aprobado el 2026-12-31** (el autor eligió las tres mejoras y pidió seguir sin revisiones intermedias).

## Uso diario
- **Buscar (`Cmd+F`)** en la pantalla y el historial. Sin mayúsculas en el texto, ignora mayúsculas. `Intro` va hacia arriba (lo más antiguo), `Mayús+Intro` hacia abajo; `Cmd+G` y `Cmd+Mayús+G` hacen lo mismo. `Esc` cierra. El historial se recorre en segundo plano y por trozos, soltando `Term` entre uno y otro.
- **Zoom (`Cmd +`, `Cmd -`, `Cmd 0`)** para toda la app. Se recuerda.
- **Aviso al cerrar** (`Cmd+W`, `×`, botón rojo, `Cmd+Q`) si en primer plano hay algo que no sea un shell. Se apaga con `confirm_close = false`.
- **Renombrar (`Cmd+R`)**, además del doble clic.
- **Todo se conserva al cerrar:** también las terminales sin fijar, con nombre, carpeta, icono, orden, cuál estaba activa y las divisiones. Vuelven apagadas y se abren al verlas. No se guarda lo que había en pantalla ni los procesos.

## Estado en la barra
- Anillo: una orden lleva más de 1 s en marcha. Punto verde: terminó mientras no la mirabas. Punto rojo: falló. Se borra al verla. `Ctrl+C` (130) no es un fallo.
- Un Espacio con novedades lleva un punto junto a su icono.
- Notificación si la orden duró 10 s o más y la app no está delante. El clic lleva a la terminal. macOS solo las entrega a apps empaquetadas: con `cargo run` no salen.
- Necesita la integración de zsh u otro shell con OSC 133.

## Ventana dividida, como en Arc
- Arrastrar una fila de la barra al contenido la coloca al lado: se ilumina la mitad donde va a caer. Hasta 4 paneles, todos en fila o todos en columna.
- Los paneles de un grupo comparten una fila en la barra, con una ficha cada uno. El grupo aparece donde esté su primera terminal.
- Cada panel tiene una cabecera para arrastrarlo: a otro lado, para recolocarlo, o a la barra, para separarlo.
- El separador se arrastra; con doble clic se igualan.
- `Cmd+Opt+D` divide a la derecha, `Cmd+Opt+Mayús+D` hacia abajo, `Cmd+Mayús+←/→` cambia de panel.
- `Cmd+W` cierra solo el panel. `Cmd+D` fija o suelta el grupo entero.
- Modelo plano (un eje y una lista con pesos), no un árbol: es lo que hace Arc y basta para 4 paneles.
