#!/usr/bin/env bash
set -euo pipefail

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
asset=$(realpath "$1")
(cd "$root" && "$asset" --appimage-extract >/dev/null)
python3 - "$root/squashfs-root" .github/scripts/appimage-excludelist.txt <<'PY'
import fnmatch
import sys
from pathlib import Path

patterns = """
ld-linux* libc.so* libm.so* libmvec.so* libpthread.so* libdl.so* librt.so*
libresolv.so* libutil.so* libnss_*.so* libanl.so* libthread_db.so*
libGL*.so* libEGL*.so* libOpenGL*.so* libGLES*.so* libglapi.so* libvulkan*.so*
libdrm*.so* libgbm*.so* libMesa*.so* *_dri.so* libwayland-*.so* libX11*.so*
libxcb.so* libfontconfig.so*
libxcb-dri*.so* libxcb-glx.so* libxcb-present.so* libxcb-sync.so*
""".split()
patterns += [
    line.split("#", 1)[0].strip()
    for line in Path(sys.argv[2]).read_text().splitlines()
    if line.split("#", 1)[0].strip()
]
bundled = [
    str(path.relative_to(sys.argv[1])) for path in Path(sys.argv[1]).rglob("*")
    if any(fnmatch.fnmatchcase(path.name, pattern) for pattern in patterns)
]
if bundled:
    sys.exit("AppImage bundles host libraries:\n" + "\n".join(sorted(bundled)))
PY
