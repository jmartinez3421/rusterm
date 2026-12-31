#!/bin/sh
# Genera assets/app-icon/icon.icns a partir de icon.svg. Solo hace falta al cambiar el dibujo.
# Necesita macOS y Google Chrome, que es quien pinta el SVG con sus sombras.
set -eu
cd "$(dirname "$0")/../assets/app-icon"
chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/icon.iconset"

printf '<style>*{margin:0}svg{display:block;width:1024px;height:1024px}</style>%s' "$(cat icon.svg)" > "$work/icon.html"
"$chrome" --headless=new --user-data-dir="$work/profile" --hide-scrollbars \
  --default-background-color=00000000 --window-size=1024,1024 \
  --screenshot="$work/icon.png" "file://$work/icon.html" 2>/dev/null

for size in 16 32 128 256 512; do
  sips -z $size $size "$work/icon.png" --out "$work/icon.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$work/icon.png" --out "$work/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$work/icon.iconset" -o icon.icns
