import json
import os
import re
import subprocess
import sys
import tempfile
from functools import cache
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen


VERSION = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:[-+][0-9A-Za-z.+-]+)?"
ADVISORY_LINK = re.compile(r"/(?:advisories|advisory|cve)/(GHSA-[0-9a-z-]+|RUSTSEC-\d{4}-\d+|CVE-\d{4}-\d+)(?:\.html)?$")
PLATFORM = "x86_64 Linux"


@cache
def is_released(package, version):
    request = Request(
        f"https://crates.io/api/v1/crates/{quote(package, safe='')}/{quote(version, safe='')}",
        headers={"User-Agent": "yrmuq/tenka CI (https://github.com/yrmuq/tenka)"},
    )
    try:
        with urlopen(request, timeout=20) as response:
            release = json.load(response)["version"]
    except HTTPError as error:
        if error.code == 404:
            return False
        raise
    return release["num"] == version and not release["yanked"]


def fixed_versions(value):
    for candidate in value.split(","):
        match = re.fullmatch(rf"\s*(?:>=\s*|=\s*)?({VERSION})\s*", candidate)
        if match:
            yield match[1]


def classify(raw, metadata, released=is_released):
    cargo = [
        result for result in raw.get("Results", [])
        if result.get("Type") == "cargo" and Path(result["Target"]).name == "Cargo.lock"
    ]
    if not cargo or not any(result.get("Packages") for result in cargo):
        raise ValueError("Trivy did not inventory Cargo.lock")
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    packages = {
        (package["name"], package["version"]): package["source"]
        for package in metadata["packages"] if package["id"] in resolved
    }

    findings = []
    seen = set()
    for result in raw["Results"]:
        for item in result.get("Vulnerabilities") or ():
            package = item["PkgName"]
            installed = item["InstalledVersion"]
            advisory = item["VulnerabilityID"]
            key = (result["Target"], advisory, package, installed)
            if key in seen:
                continue
            seen.add(key)
            applicable = result in cargo and (package, installed) in packages
            registry = packages.get((package, installed), None) == "registry+https://github.com/rust-lang/crates.io-index"
            supplied = item.get("FixedVersion") or ""
            fixes = sorted({v for v in fixed_versions(supplied) if released(package, v)}) if applicable and registry else []
            severity = item.get("Severity") or "UNKNOWN"
            primary = ADVISORY_LINK.search(item.get("PrimaryURL") or "")
            also = set(item.get("VendorIDs") or ())
            if primary:
                also.add(primary[1])
            findings.append({
                "advisory": advisory, "aliases": sorted(also),
                "package": package, "installed": installed, "suggested": supplied, "fixes": fixes,
                "severity": severity, "platform": PLATFORM if applicable else "Outside the Linux target",
                "target": result["Target"], "blocks": severity in {"HIGH", "CRITICAL"} and bool(fixes),
            })
    return sorted(findings, key=lambda row: (not row["blocks"], row["package"], row["advisory"]))


def vulnerability_keys(raw):
    return {
        (result["Target"], item["VulnerabilityID"], item["PkgName"], item["InstalledVersion"])
        for result in raw.get("Results", [])
        for item in result.get("Vulnerabilities") or ()
    }


def waiver_matches(report, waiver_file):
    if not waiver_file.exists():
        return []
    entries = json.loads(subprocess.check_output(
        ["yq", "-o=json", ".vulnerabilities // []", waiver_file], text=True,
    ))
    if not isinstance(entries, list):
        raise ValueError("Trivy vulnerability waivers must be a list")
    for entry in entries:
        if not isinstance(entry, dict) or not (
            entry.get("id") and entry.get("statement") and entry.get("expired_at")
            and (entry.get("paths") or entry.get("purls"))
        ):
            raise ValueError("Trivy vulnerability waivers require an ID, scope, statement and expiration")

    with tempfile.TemporaryDirectory() as directory:
        config = Path(directory) / "waiver.yaml"

        def convert(ignorefile):
            filtered = subprocess.check_output(
                ["trivy", "convert", "--ignorefile", ignorefile, "--format", "json", report / "trivy.json"],
                text=True,
            )
            return vulnerability_keys(json.loads(filtered))

        # Let Trivy validate the original file and resolve paths, purls and expiration.
        convert(waiver_file)
        baseline = convert("/dev/null")
        matches = []
        # Evaluate entries individually so overlapping scopes don't appear obsolete.
        for index, entry in enumerate(entries):
            # Preserve YAML timestamp tags when isolating a date-only value.
            with config.open("w") as stream:
                subprocess.run(
                    ["yq", "-o=yaml", f'{{"vulnerabilities": [.vulnerabilities[{index}]]}}', waiver_file],
                    stdout=stream, check=True,
                )
            matches.append((entry, baseline - convert(config)))
        return matches


def markdown(value):
    return str(value).replace("|", "&#124;").replace("\n", " ").replace("\r", " ").replace("`", "'")


def main():
    report, metadata = map(Path, sys.argv[1:])
    findings = classify(json.loads((report / "trivy.json").read_text()), json.loads(metadata.read_text()))
    matches = (
        waiver_matches(report, Path(".trivyignore.yaml"))
        if os.environ.get("CHECK_WAIVERS") == "true" else []
    )
    waived = set().union(*(keys for _, keys in matches))
    blocking = set()
    for row in findings:
        key = (row["target"], row["advisory"], row["package"], row["installed"])
        row["waived"] = key in waived
        if row["blocks"]:
            blocking.add(key)
    (report / "findings.json").write_text(json.dumps(findings, indent=2) + "\n")
    if os.environ.get("CLEANUP_WAIVERS") == "true":
        obsolete = [index for index, (_, keys) in enumerate(matches) if not keys]
        (report / "obsolete-waivers.json").write_text(json.dumps(obsolete) + "\n")
    print("### Trivy vulnerability scan")
    if not findings:
        print("No vulnerabilities reported for this checkout.")
        return
    print("| Advisory | Package | Platform | Installed | Verified fix | Severity | Blocks release |")
    print("| --- | --- | --- | --- | --- | --- | --- |")
    for row in findings:
        fix = ", ".join(row["fixes"]) or (f"Unverified ({row['suggested']})" if row["suggested"] else "None")
        values = (
            row["advisory"], row["package"], row["platform"], row["installed"], fix,
            row["severity"], ("Waived" if row["waived"] else "Yes") if row["blocks"] else "No",
        )
        print("| " + " | ".join(map(markdown, values)) + " |")


    if os.environ.get("RELEASE_SCAN") != "true":
        return
    print("\n### Active waivers for release-blocking findings")
    active = [entry for entry, keys in matches if blocking & keys]
    if active:
        print("| Advisory | Statement | Expires |")
        print("| --- | --- | --- |")
        for entry in active:
            print("| " + " | ".join(markdown(entry[key]) for key in ("id", "statement", "expired_at")) + " |")
    else:
        print("None.")


if __name__ == "__main__":
    main()
