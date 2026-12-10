import re
import subprocess
import sys
import tomllib
from pathlib import Path


ACTION = re.compile(r"uses:\s+([^@\s]+)@([a-f0-9]{40})\s+#\s+v(\d+)\.\d+\.\d+")
UPDATE = re.compile(r"version-update:semver-major", re.IGNORECASE)
CARGO_MANIFESTS = {"Cargo.lock", "Cargo.toml", "crates/tenka-core/Cargo.toml", "crates/tenka-gui/Cargo.toml"}
COMPOSITE = re.compile(r"\.github/actions/[^/]+/action\.ya?ml")
WORKFLOW = re.compile(r"\.github/workflows/[^/]+\.ya?ml")


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def major(version):
    numbers = tuple(map(int, re.match(r"^(\d+)\.(\d+)\.(\d+)", version).groups()))
    return numbers[:2] if numbers[0] == 0 else numbers[:1]


def crates(lockfile):
    return {
        (pkg["name"], pkg["source"], pkg["version"])
        for pkg in tomllib.loads(lockfile)["package"] if "source" in pkg
    }


def contains_major(before, after):
    for name, source, old in before - after:
        for new_name, new_source, new in after - before:
            if name == new_name and source == new_source and major(old) != major(new):
                return True
    return False


def action_change_safe(before, after):
    previous = [(owner, version) for owner, _, version in ACTION.findall(before)]
    proposed = [(owner, version) for owner, _, version in ACTION.findall(after)]
    normalize = lambda content: ACTION.sub(r"uses: \1@PIN", content)
    return previous == proposed and normalize(before) == normalize(after)


def pin_changes_safe(base):
    old = dict(line.split("=", 1) for line in git("show", f"{base}:.github/scripts/appimage-pins.env").splitlines())
    new = dict(line.split("=", 1) for line in Path(".github/scripts/appimage-pins.env").read_text().splitlines())
    return major(old["APPIMAGETOOL_TAG"]) == major(new["APPIMAGETOOL_TAG"])


def approved(base, source, body):
    paths = set(git("diff", "--cached", "--name-only", base).splitlines())
    if not paths or UPDATE.search(body):
        return False
    if source.startswith("tenka-ci/waivers-"):
        return paths == {".trivyignore.yaml"}
    if source.startswith("tenka-ci/pins-"):
        allowed = {".github/flatpak/io.github.yrmuq.tenka.yml", ".github/actions/build/action.yml",
                   ".github/scripts/appimage-pins.env"} | {path for path in paths if WORKFLOW.fullmatch(path)}
        return paths <= allowed and (".github/scripts/appimage-pins.env" not in paths or pin_changes_safe(base))
    if paths <= CARGO_MANIFESTS:
        return not contains_major(crates(git("show", f"{base}:Cargo.lock")), crates(Path("Cargo.lock").read_text()))
    return source.startswith("dependabot/") and all(
        (WORKFLOW.fullmatch(path) or COMPOSITE.fullmatch(path))
        and action_change_safe(git("show", f"{base}:{path}"), Path(path).read_text())
        for path in paths
    )


if __name__ == "__main__":
    base, source, pr = sys.argv[1:]
    import json
    from os import environ

    merge = approved(base, source, json.loads(pr).get("body") or "")
    with Path(environ["GITHUB_OUTPUT"]).open("a") as out:
        print(f"eligible={str(merge).lower()}", file=out)
    if not merge:
        print("The update requires manual review. Its pull request and source branch remain open.")
