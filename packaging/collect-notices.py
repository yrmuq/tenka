"""Collect upstream notices for dependencies distributed in the package."""

import json
import sys
from pathlib import Path

metadata = json.load(sys.stdin)
packages = {package["id"]: package for package in metadata["packages"]}
nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
app = next(package["id"] for package in packages.values() if package["name"] == "tenka")
queue = [app]
visited = set()

vendored = {
    "epaint_default_fonts": ["fonts"],
    "jpegxl-src": [
        "libjxl",
        "libjxl/third_party/brotli",
        "libjxl/third_party/highway",
        "libjxl/third_party/skcms",
    ],
    "libwebp-sys": ["vendor"],
}

font_notices = {"Hack-Regular.txt", "OFL.txt", "UFL.txt", "egui-icons.txt", "emoji-icon-font-mit-license.txt"}
missing_fonts = font_notices.copy()

golos_notice = Path(metadata["workspace_root"]) / "assets/fonts/OFL.txt"
if not golos_notice.is_file() or not golos_notice.stat().st_size:
    sys.exit("[E255] Missing bundled font notices: Golos Text")
print(f"## Golos Text (OFL-1.1)\n\n{golos_notice.read_text(encoding='utf-8')}\n")

while queue:
    current = queue.pop()
    if current in visited:
        continue
    visited.add(current)
    queue.extend(
        dep["pkg"]
        for dep in nodes[current]["deps"]
        if any(kind["kind"] is None for kind in dep["dep_kinds"])
        or (packages[current]["name"], packages[dep["pkg"]]["name"])
        == ("jpegxl-sys", "jpegxl-src")
    )

for package in sorted((packages[id_] for id_ in visited), key=lambda p: (p["name"], p["version"])):
    root = Path(package["manifest_path"]).parent
    if package["source"] is None and not root.is_relative_to(Path(metadata["workspace_root"]) / "vendor"):
        continue
    paths = sorted(
        path
        for location in ["", *vendored.get(package["name"], [])]
        if (root / location).is_dir()
        for path in (root / location).iterdir()
        if path.is_file() and (path.name in font_notices or path.name.upper().startswith(
            ("LICENSE", "LICENCE", "COPYING", "NOTICE", "PATENTS", "OFL", "UFL")
        ))
    )
    print(f"## {package['name']} {package['version']} ({package['license']})\n")
    if not paths:
        print("No separate notice text was found in the dependency archive.\n")
    for path in paths:
        if package["name"] == "epaint_default_fonts" and path.stat().st_size:
            missing_fonts.discard(path.name)
        print(f"### {path.relative_to(root)}\n\n{path.read_text(errors='replace')}\n")

if missing_fonts:
    sys.exit(f"[E255] Missing bundled font notices: {sorted(missing_fonts)}")
