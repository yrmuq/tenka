import json
import re
import subprocess
from pathlib import Path
from urllib.request import urlopen


def fetch(url):
    with urlopen(url, timeout=30) as response:
        return response.read().decode()


def available_image(image, tag):
    try:
        fetch(f"https://hub.docker.com/v2/repositories/library/{image}/tags/{tag}/")
    except OSError:
        return False
    return True


def update(path, pattern, replacement):
    content = path.read_text()
    revised = re.sub(pattern, replacement, content)
    if revised != content:
        path.write_text(revised)


ubuntu_releases = fetch("https://changelogs.ubuntu.com/meta-release-lts")
ubuntu = max(re.findall(r"^Version: (\d{2}\.04)(?:\.\d+)? LTS$", ubuntu_releases, re.M))
runner = fetch(f"https://raw.githubusercontent.com/actions/runner-images/main/images/ubuntu/Ubuntu{ubuntu.replace('.', '')}-Readme.md")
if f"Ubuntu {ubuntu}" not in runner or not available_image("ubuntu", ubuntu):
    raise ValueError(f"Ubuntu {ubuntu} is missing the standard GitHub runner or container image")

fedora_releases = json.loads(fetch("https://fedoraproject.org/releases.json"))
fedora = str(max(int(row["version"]) for row in fedora_releases if str(row["version"]).isdigit()))
if not available_image("fedora", fedora):
    raise ValueError(f"The Fedora {fedora} container image is not available")

runtime_refs = subprocess.check_output(
    ["flatpak", "remote-ls", "--user", "--runtime", "--arch=x86_64", "--columns=application,branch", "flathub"],
    text=True,
)
supported = {}
for row in runtime_refs.splitlines():
    fields = row.split()
    if len(fields) == 2 and re.fullmatch(r"\d{2}\.08", fields[1]):
        supported.setdefault(fields[1], set()).add(fields[0])
required = {"org.freedesktop.Platform", "org.freedesktop.Sdk", "org.freedesktop.Sdk.Extension.rust-stable"}
runtime = max(branch for branch, refs in supported.items() if required <= refs)

for workflow in Path(".github/workflows").glob("*.yml"):
    update(workflow, r"(runs-on: ubuntu-)\d{2}\.04", rf"\g<1>{ubuntu}")
build = Path(".github/actions/build/action.yml")
update(build, r"ubuntu:\d{2}\.04", f"ubuntu:{ubuntu}")
update(build, r"fedora:\d+", f"fedora:{fedora}")
update(Path(".github/flatpak/io.github.yrmuq.tenka.yml"), r"runtime-version: '\d{2}\.08'", f"runtime-version: '{runtime}'")
