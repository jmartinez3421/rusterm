#!/bin/sh
# Empaqueta Rusterm: deja Rusterm.app y Rusterm.dmg en target/bundle/.
# La firma es local (ad hoc): en otro Mac hay que abrirla la primera vez desde
# Ajustes del Sistema > Privacidad y seguridad.
set -eu
cd "$(dirname "$0")/.."

# Sin esto, el binario llevaría dentro las rutas de quien lo compila, con su nombre de usuario.
# Fuera de la carpeta personal, porque los shaders de Metal guardan la ruta donde se compilan.
export CARGO_TARGET_DIR=/tmp/rusterm-dist
RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/rusterm" \
  cargo build --release --locked
binary=$CARGO_TARGET_DIR/release/rusterm
if strings -a "$binary" | grep -qF "$HOME"; then
  echo "error: el binario contiene rutas de $HOME" >&2
  exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
minimum=$(vtool -show-build "$binary" | awk '$1 == "minos" { print $2; exit }')
out=target/bundle
app="$out/Rusterm.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/rusterm"
cp assets/app-icon/icon.icns "$app/Contents/Resources/icon.icns"
python3 scripts/licenses.py > "$app/Contents/Resources/licencias.txt"

# Los permisos los pide macOS en nombre de la app cuando los necesita algo que se ejecuta en ella.
ask="Un programa que se ejecuta en Rusterm quiere usarlo."
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>dev.rusterm.app</string>
  <key>CFBundleName</key><string>Rusterm</string>
  <key>CFBundleDisplayName</key><string>Rusterm</string>
  <key>CFBundleExecutable</key><string>rusterm</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDevelopmentRegion</key><string>es</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Ejecutable de terminal</string>
      <key>CFBundleTypeRole</key><string>Shell</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.unix-executable</string>
        <string>com.apple.terminal.shell-script</string>
      </array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Carpeta</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array><string>public.folder</string></array>
    </dict>
  </array>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>$minimum</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>$ask</string>
  <key>NSBluetoothAlwaysUsageDescription</key><string>$ask</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>$ask</string>
  <key>NSCameraUsageDescription</key><string>$ask</string>
  <key>NSContactsUsageDescription</key><string>$ask</string>
  <key>NSLocalNetworkUsageDescription</key><string>$ask</string>
  <key>NSLocationUsageDescription</key><string>$ask</string>
  <key>NSMicrophoneUsageDescription</key><string>$ask</string>
  <key>NSPhotoLibraryUsageDescription</key><string>$ask</string>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# Imagen de disco con un acceso a Aplicaciones, para instalar arrastrando.
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname Rusterm -srcfolder "$staging" -format UDZO -ov \
  "$out/Rusterm.dmg"
ls -lh "$out"
