import json
import re
import sys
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


def markdown(value):
    return str(value).replace("|", "&#124;").replace("\n", " ").replace("\r", " ").replace("`", "'")


def main():
    report, metadata = map(Path, sys.argv[1:])
    findings = classify(json.loads((report / "trivy.json").read_text()), json.loads(metadata.read_text()))
    (report / "findings.json").write_text(json.dumps(findings, indent=2) + "\n")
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
            row["severity"], "Yes" if row["blocks"] else "No",
        )
        print("| " + " | ".join(map(markdown, values)) + " |")


if __name__ == "__main__":
    main()
