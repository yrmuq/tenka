import base64
import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path


GHSA = r"GHSA-[23456789cfghjmpqrvwx]{4}-[23456789cfghjmpqrvwx]{4}-[23456789cfghjmpqrvwx]{4}"
ADVISORY = rf"(?:{GHSA}|CVE-\d{{4}}-\d{{4,}}|RUSTSEC-\d{{4}}-\d{{4,}})"
MARKER = re.compile(r"<!-- tenka-security: (.+) -->")
CRATE = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]*")
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?")
ALLOWED_MANIFESTS = {"Cargo.lock", "Cargo.toml", "crates/tenka-core/Cargo.toml", "crates/tenka-gui/Cargo.toml"}


def version(value):
    match = VERSION.fullmatch(value)
    if not match:
        raise ValueError(f"Unrecognized crate version {value}")
    ordering = tuple((0, int(part)) if part.isdigit() else (1, part) for part in (match[4] or "").split("."))
    return (*map(int, match.groups()[:3]), match[4] is None, ordering)


def in_range(installed, affected):
    current = version(installed)
    for constraint in affected.split(","):
        match = re.fullmatch(r"\s*(>=|<=|>|<|=)?\s*([^\s]+)\s*", constraint)
        if not match:
            raise ValueError(f"Unrecognized advisory range {affected}")
        limit = version(match[2])
        if not {
            None: current == limit, "=": current == limit, ">": current > limit,
            "<": current < limit, ">=": current >= limit, "<=": current <= limit,
        }[match[1]]:
            return False
    return True


def command(*args, cwd=None, env=None):
    return subprocess.check_output(args, cwd=cwd, env=env, text=True).strip()


def api(endpoint, *options):
    return json.loads(command("gh", "api", endpoint, *options))


def all_rows(endpoint):
    return [json.loads(row) for row in command("gh", "api", endpoint, "--paginate", "--jq", ".[]").splitlines()]


def section(report, name):
    return json.loads((report / f"{name}.json").read_text())


def aliases(row):
    return {row["advisory"], *row["aliases"]}


def lock_versions(content):
    return {
        (pkg["name"], pkg["version"]) for pkg in tomllib.loads(content).get("package", [])
        if pkg.get("source") == "registry+https://github.com/rust-lang/crates.io-index"
    }


def raise_direct_requirement(checkout, package, fixed):
    dependency_table = re.compile(r"\[(?:[^\]]*\.)?(?:dependencies|dev-dependencies|build-dependencies)\]")
    key = re.compile(rf"\s*{re.escape(package)}\s*=\s*(.*)")
    changed = False
    for filename in sorted(ALLOWED_MANIFESTS - {"Cargo.lock"}):
        manifest = checkout / filename
        lines = manifest.read_text().splitlines(keepends=True)
        inside = False
        edited = False
        for index, line in enumerate(lines):
            if line.lstrip().startswith("["):
                inside = dependency_table.fullmatch(line.strip()) is not None
            match = key.fullmatch(line.rstrip("\n")) if inside else None
            if not match:
                continue
            declaration = match[1]
            if declaration.startswith('"'):
                start = match.start(1)
            elif declaration.startswith("{") and not re.search(r"\b(?:package|path|git|registry)\s*=", declaration):
                entry = re.search(r'\bversion\s*=\s*"', declaration)
                if not entry:
                    continue
                start = match.start(1) + entry.end() - 1
            else:
                continue
            end = line.index('"', start + 1)
            lines[index] = line[:start + 1] + fixed + line[end:]
            edited = True
        if edited:
            manifest.write_text("".join(lines))
            changed = True
    return changed


def pr_marker(pr):
    match = MARKER.search(pr.get("body") or "")
    if not match:
        return []
    records = json.loads(match[1])
    if not isinstance(records, list) or not records or any(
        not CRATE.fullmatch(row["package"]) or not re.fullmatch(ADVISORY, row["advisory"])
        for row in records
    ):
        raise ValueError("Invalid security PR marker")
    return records


def marker(records):
    return "<!-- tenka-security: " + json.dumps(records, separators=(",", ":"), sort_keys=True) + " -->"


def verify(report, pr):
    records = pr_marker(pr)
    if not records and pr["head"]["ref"].startswith("dependabot/"):
        for advisory in sorted(set(re.findall(rf"github\.com/advisories/({GHSA})", pr.get("body") or ""))):
            data = api(f"advisories/{advisory}")
            records.extend({"package": rule["package"]["name"], "advisory": advisory}
                for rule in data["vulnerabilities"] if rule["package"]["ecosystem"] == "rust")
    if not records and pr["head"]["ref"].startswith("tenka-ci/security-"):
        raise ValueError("[E211] The security PR has no verifiable advisory")
    findings = section(report, "findings")
    for item in records:
        for row in findings:
            if row["package"] == item["package"] and item["advisory"] in aliases(row):
                raise ValueError(f"[E212] {item['advisory']} remains in {item['package']} {row['installed']}")


def repo_file(repo, ref, filename="Cargo.lock"):
    file = api(f"repos/{repo}/contents/{filename}?ref={ref}")
    if file["encoding"] != "base64":
        raise ValueError(f"Unexpected content encoding for {filename}")
    return base64.b64decode(file["content"]).decode()


def source_branch(pr, repo):
    return (
        (pr.get("user") or {}).get("login") == "dependabot[bot]"
        and (pr["head"].get("repo") or {}).get("full_name") == repo
        and pr["head"]["ref"].startswith("dependabot/")
    )


def remove_obsolete_waivers(report, checkout, repo, sha, prs):
    obsolete = section(report, "obsolete-waivers")
    if not obsolete:
        return
    path = ".trivyignore.yaml"
    branch = f"tenka-ci/waivers-{sha[:12]}"
    if any(pr["head"]["ref"] == branch for pr in prs):
        return
    if not (checkout / path).is_file() or (checkout / path).is_symlink():
        raise ValueError("The scanned waiver file is missing or is not a regular file")
    entries = json.loads(command("yq", "-o=json", ".vulnerabilities", path, cwd=checkout))
    if not isinstance(obsolete, list) or not isinstance(entries, list) or any(
        type(index) is not int or not 0 <= index < len(entries) for index in obsolete
    ):
        raise ValueError("The scan returned invalid waiver indices")
    for index in sorted(set(obsolete), reverse=True):
        command("yq", "-i", f"del(.vulnerabilities[{index}])", path, cwd=checkout)
    remaining = json.loads(command("yq", "-o=json", ".vulnerabilities", path, cwd=checkout))
    if remaining != [entry for index, entry in enumerate(entries) if index not in obsolete]:
        raise ValueError("The cleanup changed more than the obsolete waiver entries")
    if api(f"repos/{repo}/git/ref/heads/main")["object"]["sha"] != sha:
        raise ValueError("[E216] main changed after the scan")
    command("git", "add", "--", path, cwd=checkout)
    command(
        "git", "-c", "user.name=github-actions[bot]", "-c",
        "user.email=41898282+github-actions[bot]@users.noreply.github.com",
        "commit", "-m", "Remove obsolete Trivy waivers", cwd=checkout,
    )
    command("git", "push", "origin", f"HEAD:refs/heads/{branch}", cwd=checkout)
    command(
        "gh", "pr", "create", "--repo", repo, "--base", "main", "--head", branch,
        "--title", "Remove obsolete Trivy waivers",
        "--body", f"Trivy found {len(set(obsolete))} expired or unmatched waivers on `{sha}`.",
    )
    command("git", "switch", "--detach", sha, cwd=checkout)


def triage(report, checkout):
    repo = os.environ["GITHUB_REPOSITORY"]
    sha = (report / "sha").read_text().strip()
    if not re.fullmatch(r"[a-f0-9]{40}", sha) or sha != os.environ["SCANNED_SHA"]:
        raise ValueError("[E213] The report does not match the scan job")
    if command("git", "rev-parse", "HEAD", cwd=checkout) != sha:
        raise ValueError("[E214] The updater checkout is not the scanned SHA")
    if command("git", "rev-parse", "HEAD^{tree}", cwd=checkout) != (report / "tree").read_text().strip():
        raise ValueError("[E215] The report does not describe the scanned tree")
    if api(f"repos/{repo}/git/ref/heads/main")["object"]["sha"] != sha:
        raise ValueError("[E216] main changed after the scan")
    findings = section(report, "findings")
    versions = lock_versions((checkout / "Cargo.lock").read_text())
    def main_is_current():
        return api(f"repos/{repo}/git/ref/heads/main")["object"]["sha"] == sha
    prs = all_rows(f"repos/{repo}/pulls?state=open&per_page=100")
    remove_obsolete_waivers(report, checkout, repo, sha, prs)
    proposed = [
        lock_versions(repo_file(repo, pr["head"]["sha"]))
        for pr in prs if pr["base"]["ref"] == "main" and source_branch(pr, repo)
    ]
    grouped = {}
    for row in findings:
        if row["fixes"] and not row.get("waived", False):
            grouped.setdefault((row["package"], row["installed"]), []).append(row)
    for (name, installed), rows in grouped.items():
        if not CRATE.fullmatch(name) or not VERSION.fullmatch(installed) or (name, installed) not in versions:
            raise ValueError("[E217] An update candidate does not match the Rust lockfile")
        fixes = {fix for row in rows for fix in row["fixes"]}
        linked = {advisory for row in rows for advisory in aliases(row)}
        if any((name, installed) not in lock and any((name, fix) in lock for fix in fixes) for lock in proposed):
            continue
        if any(
            item["package"] == name and item["advisory"] in linked
            for pr in prs if (pr.get("user") or {}).get("login") == "github-actions[bot]"
            for item in pr_marker(pr)
        ):
            continue
        branch = f"tenka-ci/security-{name}-{installed.replace('+', '-')}-{sha[:12]}"
        if any(pr["head"]["ref"] == branch for pr in prs):
            continue
        candidates = sorted((fix for fix in fixes if version(fix) > version(installed)), key=version)
        cargo_env = {key: value for key, value in os.environ.items() if key not in {"GH_TOKEN", "GITHUB_TOKEN"}}
        for patch in candidates:
            if not main_is_current():
                raise ValueError("[E216] main changed after the scan")
            update = ["cargo", "update", "--package", f"{name}@{installed}", "--precise", patch]
            first = subprocess.run(update, cwd=checkout, env=cargo_env, check=False)
            if first.returncode and raise_direct_requirement(checkout, name, patch):
                subprocess.run(update, cwd=checkout, env=cargo_env, check=False)
            updated = lock_versions((checkout / "Cargo.lock").read_text())
            if (name, installed) in updated or (name, patch) not in updated:
                command("git", "restore", "--", *sorted(ALLOWED_MANIFESTS), cwd=checkout)
                continue
            records = [{"package": name, "advisory": row["advisory"]} for row in rows]
            command("git", "add", "--", *sorted(ALLOWED_MANIFESTS), cwd=checkout)
            command(
                "git", "-c", "user.name=github-actions[bot]", "-c",
                "user.email=41898282+github-actions[bot]@users.noreply.github.com",
                "commit", "-m", f"Fix {name} dependency advisories", cwd=checkout,
            )
            command("git", "push", "origin", f"HEAD:refs/heads/{branch}", cwd=checkout)
            command(
                "gh", "pr", "create", "--repo", repo, "--base", "main", "--head", branch,
                "--title", f"Fix {name} dependency advisories",
                "--body", f"Verified crates.io release {installed} → {patch}. A new Trivy scan gates merge.\n\n{marker(records)}",
            )
            command("git", "switch", "--detach", sha, cwd=checkout)
            break
        else:
            print(f"[E218] No available release of {name} fits the Cargo manifests ({installed}).")


if __name__ == "__main__":
    operation, report, argument = sys.argv[1:]
    if operation == "verify":
        verify(Path(report), json.loads(Path(argument).read_text()))
    elif operation == "triage":
        triage(Path(report), Path(argument))
    else:
        raise ValueError(f"Unknown operation {operation}")
