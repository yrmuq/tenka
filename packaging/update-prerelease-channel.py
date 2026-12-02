import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


APPIMAGE = "Tenka-x86_64.AppImage"


def choose(releases):
    candidates = []
    for release in releases:
        version = re.fullmatch(r"v(\d+)\.(\d+)\.(\d+)", release["tag_name"])
        if not version or release["draft"] or release["prerelease"] != (version[3] != "0"):
            continue
        assets = {
            asset["name"]: asset for asset in release["assets"]
            if asset["state"] == "uploaded"
        }
        if APPIMAGE in assets and "SHA256SUMS" in assets:
            candidates.append((tuple(map(int, version.groups())), release["tag_name"], assets[APPIMAGE]))
    if not candidates:
        raise ValueError("No published Tenka AppImage can serve the prerelease channel")
    return max(candidates, key=lambda row: row[0])


def main():
    output = Path(sys.argv[1]).resolve() / "prerelease"
    repo = os.environ["GITHUB_REPOSITORY"]
    rows = subprocess.check_output(
        ["gh", "api", f"repos/{repo}/releases?per_page=100", "--paginate", "--jq", ".[]"], text=True
    )
    _, tag, asset = choose(json.loads(release) for release in rows.splitlines())
    url = f"https://github.com/{repo}/releases/download/{tag}/{APPIMAGE}"
    if asset["browser_download_url"] != url:
        raise ValueError("Unexpected AppImage download URL")
    output.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory() as folder:
        subprocess.run(
            ["gh", "release", "download", tag, "--repo", repo, "--dir", folder,
             "--pattern", APPIMAGE, "--pattern", "SHA256SUMS"],
            check=True,
        )
        image = Path(folder) / APPIMAGE
        with image.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        with image.open("rb") as stream:
            zsync_digest = hashlib.file_digest(stream, "sha1").hexdigest()
        checksums = (Path(folder) / "SHA256SUMS").read_text().splitlines()
        if f"{digest}  {APPIMAGE}" not in checksums or asset["digest"] != f"sha256:{digest}":
            raise ValueError("Channel source failed the published SHA-256 checks")
        result = output / f"{APPIMAGE}.zsync"
        subprocess.run(["zsyncmake", "-u", url, "-o", str(result), APPIMAGE], cwd=folder, check=True)
        header = result.read_bytes().split(b"\n\n", 1)[0].splitlines()
        expected = (
            f"URL: {url}", f"Filename: {APPIMAGE}",
            f"Length: {image.stat().st_size}", f"SHA-1: {zsync_digest}",
        )
        if any(value.encode() not in header for value in expected):
            raise ValueError("The generated channel metadata points to another asset")
    print(f"Prerelease update channel will now serve {tag}.")


if __name__ == "__main__":
    main()
