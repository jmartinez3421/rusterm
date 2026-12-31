#!/usr/bin/env python3
"""Reúne los avisos de licencia de las dependencias, para distribuirlos con la app."""

import json
import pathlib
import subprocess

metadata = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked",
         "--filter-platform", "aarch64-apple-darwin"]
    )
)
used = {node["id"] for node in metadata["resolve"]["nodes"]}
# Muchas comparten el mismo texto: se escribe una vez, con todas las que lo usan.
texts: dict[str, list[str]] = {}
for package in metadata["packages"]:
    if package["id"] not in used or package["source"] is None:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    name = f'{package["name"]} {package["version"]} ({package["license"] or "ver su página"})'
    files = sorted(
        path
        for path in folder.iterdir()
        if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))
    )
    for path in files:
        texts.setdefault(path.read_text(errors="replace").strip(), []).append(name)
    if not files:
        texts.setdefault("Sin archivo de licencia en el paquete.", []).append(name)

for path in ["assets/fonts/OFL.txt", "assets/icons/LICENSE", "assets/icons/LICENSE-simple-icons.md"]:
    texts.setdefault(pathlib.Path(path).read_text().strip(), []).append(path)

print("Rusterm incluye el trabajo de estos proyectos.\n")
for text, names in sorted(texts.items(), key=lambda item: item[1][0].lower()):
    print("=" * 80, *sorted(set(names)), "-" * 80, text, "", sep="\n")
