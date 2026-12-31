# Separar las órdenes y moverse entre ellas

**Estado: aprobado el 2026-12-31.** La orden fija y las filas en blanco las pidió el autor durante la implementación.

## Para qué
Leer cada orden como un bloque (qué se escribió, qué respondió, dónde empieza la siguiente) y saltar de una a otra con el ratón, como con los bloques de Warp.

## Qué se ve
- **Orden y salida:** lo que escribe el usuario va en azul claro. El prompt y la salida no cambian, y los colores que ponga el shell se respetan. Hasta la 0.2.1 era una franja de fondo más clara; al autor no le gustó.
- **Separación:** una línea fina encima de cada orden, también de la que se está escribiendo, con una fila en blanco antes y otra después.
- **Orden fija:** al subir por la salida de una orden, lo que se escribió queda fijo arriba, con una línea debajo. La orden siguiente la empuja al llegar. Como mucho 4 filas o un tercio de la pantalla. Un clic lleva a su principio. Estando al final no se muestra: un programa puede estar pintando en la primera fila.
- **Flechas, arriba a la derecha:** orden anterior y siguiente, igual que `Cmd+↑/↓`. Discretas hasta pasar el ratón. Se ocultan mientras se busca: la búsqueda ocupa ese sitio.
- **Ir al final, abajo a la derecha:** solo cuando no se está abajo del todo.
- Si se ha subido a mano, los saltos (botones y teclado) parten de lo que se ve, no de la última orden.
- En programas a pantalla completa no se muestra nada de esto.

## Enfoques
- **Dibujarlo sobre la grilla, con las marcas que ya hay (elegido).** No mueve el texto: copiar, buscar, seleccionar y el tamaño que ven los programas siguen igual.
- **Bloques independientes, como Warp.** Permitiría espacio entre órdenes, pero obliga a rehacer grilla, selección y búsqueda.
- **Cambiar el prompt.** Toca la configuración de `zsh` del usuario y no distingue lo ya ejecutado.

## Límites
- Las filas en blanco son filas de verdad, que escribe la integración de `zsh`: así selección, clics y tamaño siguen cuadrando. Otros shells tienen la línea sin hueco.
- `zsh` borra las marcas al repintar el prompt (`Ctrl+L`, cambio de tamaño), así que también van dentro de `PS1`, solo en memoria.
- Necesita las marcas OSC 133. Las conversaciones dentro de un agente no se separan: OpenCode no las emite.
