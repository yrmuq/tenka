import json
import os
import re
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path
from urllib.parse import urlencode


VERSION = re.compile(r"v?(\d+)\.(\d+)\.(\d+)")
SHA = re.compile(r"[a-f0-9]{40}")
MAIN = "refs/heads/main"
WEEKLY = "tenka-weekly"
PUBLISHED = "tenka-weekly-published"
APPIMAGE = "Tenka-x86_64.AppImage"
FLATPAK_REF = "Tenka.flatpakref"
FLATPAK_BUNDLE = "Tenka-x86_64.flatpak"
STABLE_ASSETS = {APPIMAGE, f"{APPIMAGE}.zsync", FLATPAK_REF, FLATPAK_BUNDLE, "SHA256SUMS"}


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def git(*args):
    return command("git", *args)


def endpoint(path):
    return f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"


def api(path, *args):
    return json.loads(command("gh", "api", endpoint(path), *args))


def rows(path, selector=".[]"):
    values = command("gh", "api", endpoint(path), "--paginate", "--jq", selector)
    return [json.loads(value) for value in values.splitlines()]


def emit(**values):
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        for key, value in values.items():
            print(f"{key}={value}", file=output)


def date(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00")).astimezone(timezone.utc)


def friday(now):
    day = now.date() - timedelta(days=(now.weekday() - 4) % 7)
    cutoff = datetime.combine(day, datetime.min.time(), timezone.utc).replace(hour=17)
    return cutoff if cutoff <= now else cutoff - timedelta(days=7)


def cutoff_tip(activities, current, cutoff):
    history = [entry for entry in activities if entry["ref"] == MAIN]
    if not history or history[0]["after"] != current:
        raise ValueError("GitHub activity has not caught up with main")
    for entry in history:
        if date(entry["timestamp"]) <= cutoff:
            return entry["after"]
    result = history[-1]["before"]
    if result == "0" * 40:
        raise ValueError("main did not exist by the cutoff")
    return result


def version_of(ref):
    version = VERSION.fullmatch(git("show", f"{ref}:VERSION"))
    return tuple(map(int, version.groups()))


def changed(base, head):
    env = {**os.environ, "GITHUB_OUTPUT": "/dev/stdout"}
    result = subprocess.check_output(
        ["bash", ".github/scripts/changes.sh", base, head], env=env, text=True,
    )
    return result.strip() == "program=true"


def stable_releases(releases):
    return {
        row["tag_name"]: row for row in releases
        if not (row["draft"] or row["prerelease"]) and VERSION.fullmatch(row["tag_name"])
    }


def latest_stable(stable):
    return max(stable, key=lambda tag: tuple(map(int, VERSION.fullmatch(tag).groups())), default="")


def allocate(records, series, cutoff):
    prefix = f"{WEEKLY}/{cutoff:%Y-%m-%d}/"
    reserved = sorted(name for name in records if name.startswith(prefix))
    if reserved:
        if len(reserved) != 1:
            raise ValueError("More than one version was reserved for this cutoff")
        return reserved[0].removeprefix(prefix), reserved[0]
    patches = []
    for name in records:
        version = VERSION.fullmatch(name.rsplit("/", 1)[-1])
        if version and ".".join(version.groups()[:2]) == series:
            patches.append(int(version[3]))
    tag = f"v{series}.{max(patches, default=0) + 1}"
    return tag, prefix + tag


def verify_release_scan(sha, merged):
    runs = rows(f"actions/workflows/trivy.yml/runs?head_sha={sha}&event=workflow_dispatch&branch=dev&per_page=100&status=success", ".workflow_runs[]")
    merge_time = date(merged)
    for run in runs:
        scanned = date(run["updated_at"])
        if (run["head_sha"] == sha and run["display_title"] == f"Pre-release Trivy {sha}"
                and timedelta(0) <= merge_time - scanned <= timedelta(hours=24)):
            return
    raise ValueError(f"No fresh, successful pre-merge Trivy scan for {sha}")


def tag_exists(tag):
    return bool(git("tag", "--list", tag))


def refresh():
    git("fetch", "origin", "--tags", "main", "dev")


def plan(mode):
    source = os.environ["GITHUB_SHA"]
    if mode == "feature":
        parents = git("rev-list", "--parents", "-n", "1", source).split()
        if len(parents) != 3 or git("show", "-s", "--format=%s", source) != "Merge branch 'dev'":
            print("No feature release: main was not updated by a dev release merge.")
            return

    refresh()
    releases = rows("releases?per_page=100")
    stable = stable_releases(releases)
    latest = latest_stable(stable)
    if mode == "feature":
        major, minor, _ = version_of(source)
        tag = f"v{major}.{minor + 1}.0"
        if tag in stable:
            print(f"{tag} was already published.")
            if latest == tag and git("rev-parse", f"{tag}^") == source:
                emit(resume=tag[1:], release_date=git("show", "-s", "--format=%cs", source))
            return
        base = latest or parents[1]
        if not changed(base, source):
            print("No feature release: there are no program changes since the last stable version.")
            return
        if subprocess.run(["git", "merge-base", "--is-ancestor", parents[2], "origin/dev"]).returncode:
            raise ValueError("The merge's second parent is not an ancestor of dev")
        verify_release_scan(parents[2], git("show", "-s", "--format=%cI", source))
        emit(source=source, version=tag[1:], release_date=git("show", "-s", "--format=%cs", source))
        return

    run = api(f"actions/runs/{os.environ['GITHUB_RUN_ID']}")
    cutoff = friday(date(run["created_at"]))
    records = set(git("tag", "--list").splitlines()) | {row["tag_name"] for row in releases}
    date_prefix = f"{WEEKLY}/{cutoff:%Y-%m-%d}/"
    reserved = next((name for name in records if name.startswith(date_prefix)), "")
    if reserved:
        source = git("rev-parse", f"{reserved}^{{commit}}")
    else:
        for attempt in range(3):
            current = api("git/ref/heads/main")["object"]["sha"]
            activity = rows("activity?ref=refs/heads/main&direction=desc&per_page=100")
            try:
                source = cutoff_tip(activity, current, cutoff)
                break
            except ValueError:
                if attempt == 2:
                    raise
                time.sleep(3)
    if not SHA.fullmatch(source):
        raise ValueError("Invalid cutoff SHA")
    git("fetch", "origin", source)
    source_series = version_of(source)[:2]
    series = ".".join(map(str, source_series))
    current_series = version_of("origin/main")[:2]
    if source_series != current_series:
        raise ValueError(f"A different stable series is already on main; cutoff {cutoff.isoformat()} is frozen at {source}")
    tag, reservation = allocate(records, series, cutoff)
    published = f"{PUBLISHED}/{cutoff:%Y-%m-%d}/{tag}"
    if published in records or tag in stable:
        print(f"The cutoff at {cutoff.isoformat()} was already published as {tag}.")
        if latest == tag:
            emit(resume=tag[1:], release_date=cutoff.date().isoformat())
        return
    base = latest or git("rev-list", "--max-parents=0", source).splitlines()[0]
    if not changed(base, source):
        print(f"No program changes for the cutoff at {cutoff.isoformat()}.")
        return
    if reservation not in records and os.environ["GITHUB_EVENT_NAME"] == "schedule":
        git("push", "origin", f"{source}:refs/tags/{reservation}")
    emit(source=source, version=tag[1:], release_date=cutoff.date().isoformat())


def set_version(version, release_date):
    old = Path("VERSION").read_text().strip()
    if old == version:
        return
    command("python3", ".github/scripts/set-version.py", old, version, release_date)


def stamp(version, release_date):
    set_version(version, release_date)
    git("add", "VERSION", "Cargo.toml", "Cargo.lock", ".github/flatpak")
    git("-c", "user.name=github-actions[bot]", "-c",
        "user.email=41898282+github-actions[bot]@users.noreply.github.com", "commit", "-m", f"Release v{version}")
    return git("rev-parse", "HEAD")


def retain_and_stamp_main(mode, source, tag, release_date):
    version = tag[1:]
    current = git("rev-parse", "origin/main")
    if mode == "weekly":
        reservation = f"{WEEKLY}/{release_date}/{tag}"
        if source != git("rev-parse", f"{reservation}^{{commit}}"):
            raise ValueError("The release source does not match the reserved cutoff")
    if (version_of(current) > tuple(map(int, version.split(".")))
            or subprocess.run(["git", "merge-base", "--is-ancestor", source, current]).returncode):
        raise ValueError(f"main has moved beyond the release version or diverged from {source}")
    if tag_exists(tag):
        target = git("rev-parse", f"refs/tags/{tag}^{{commit}}")
        if git("rev-parse", f"{target}^") != source or git("show", f"{target}:VERSION") != version:
            raise ValueError("An existing tag describes a different release")
    else:
        git("switch", "--detach", source)
        target = stamp(version, release_date)
        git("tag", tag, target)

    if current == source:
        main_target = target
    elif git("show", f"{current}:VERSION") == version:
        main_target = current
    else:
        git("switch", "--detach", current)
        main_target = stamp(version, release_date)
    git("push", "--atomic", "origin", f"{main_target}:{MAIN}", f"refs/tags/{tag}")
    return target


def asset_hashes(path, names):
    return {name: f"sha256:{command('sha256sum', str(path / name)).split()[0]}" for name in names}


def upload_assets(release, path, hashes):
    existing = {asset["name"]: asset for asset in release["assets"]}
    upload_url = release["upload_url"].split("{", 1)[0]
    for name, digest in sorted(hashes.items()):
        asset = existing.get(name)
        if asset and asset["state"] == "uploaded" and asset["digest"] == digest:
            continue
        if asset:
            command("gh", "api", "--method", "DELETE", endpoint(f"releases/assets/{asset['id']}"))
        command("gh", "api", "--method", "POST", f"{upload_url}?{urlencode({'name': name})}",
                "--header", "Content-Type: application/octet-stream", "--input", str(path / name))


def verify_assets(release, hashes):
    if {asset["name"]: (asset["state"], asset["digest"]) for asset in release["assets"]} != {
        name: ("uploaded", digest) for name, digest in hashes.items()
    }:
        raise ValueError("Published asset names or digests do not match the verified build")


def stable_asset_hashes(directory):
    path = Path(directory).resolve()
    if {entry.name for entry in path.iterdir()} != STABLE_ASSETS:
        raise ValueError("Unexpected release asset set")
    subprocess.run(["sha256sum", "--check", "SHA256SUMS"], cwd=path, check=True)
    return asset_hashes(path, STABLE_ASSETS)


def latest_for_backfill(tag):
    if not tag.startswith("v") or not VERSION.fullmatch(tag):
        raise ValueError("Expected a stable version tag")
    release = api("releases/latest")
    target = git("rev-parse", f"refs/tags/{tag}^{{commit}}")
    if (release["tag_name"] != tag or release["draft"] or release["prerelease"]
            or release["target_commitish"] != target or release["immutable"]
            or git("show", f"{target}:VERSION") != tag[1:]):
        raise ValueError("The tag is not the expected editable stable release")
    return release


def backfill_source(tag, run_id):
    if not run_id.isdecimal():
        raise ValueError("Expected a numeric feature release run ID")
    release = latest_for_backfill(tag)
    source = git("rev-parse", f"{release['target_commitish']}^")
    run = api(f"actions/runs/{run_id}")
    if (run["path"] != ".github/workflows/release.yml" or run["head_branch"] != "main"
            or run["event"] != "push" or run["head_sha"] != source or run["conclusion"] != "success"):
        raise ValueError("The run did not publish this stable release")
    manifest = git("show", f"{source}:.github/flatpak/io.github.yrmuq.tenka.yml")
    runtime = re.search(r"^runtime-version: '(\d+\.\d+)'$", manifest, re.MULTILINE)
    if not runtime:
        raise ValueError("No Flatpak runtime version in the release source")
    emit(source=source, version=tag[1:], runtime=runtime[1])


def backfill_flatpak(tag, source, directory):
    path = Path(directory).resolve()
    hashes = stable_asset_hashes(path)
    release = latest_for_backfill(tag)
    if git("rev-parse", f"{release['target_commitish']}^") != source:
        raise ValueError("The release source changed after selecting the artifacts")

    legacy_ref = "io.github.yrmuq.tenka.flatpakref"
    assets = {asset["name"]: asset for asset in release["assets"]}
    if assets.keys() - STABLE_ASSETS - {legacy_ref}:
        raise ValueError("The release has unexpected assets")
    for name in (APPIMAGE, f"{APPIMAGE}.zsync"):
        if assets.get(name, {}).get("digest") != hashes[name]:
            raise ValueError(f"{name} differs from the original build")
    old_ref = assets.get(legacy_ref, assets.get(FLATPAK_REF, {}))
    if old_ref.get("digest") != hashes[FLATPAK_REF]:
        raise ValueError("The Flatpak reference differs from the published release")

    upload_assets(release, path, {name: hashes[name] for name in (FLATPAK_REF, FLATPAK_BUNDLE, "SHA256SUMS")})
    release_path = f"releases/{release['id']}"
    if legacy_ref in assets:
        verify_assets(api(release_path), {**hashes, legacy_ref: hashes[FLATPAK_REF]})
        command("gh", "api", "--method", "DELETE", endpoint(f"releases/assets/{assets[legacy_ref]['id']}"))
    verify_assets(latest_for_backfill(tag), hashes)


def is_ci_dev_draft(release):
    source = release["target_commitish"]
    return (
        release["draft"] and release["name"] == "Tenka development build"
        and release["author"]["login"] == "github-actions[bot]" and SHA.fullmatch(source)
        and release["body"] == f"Verified development build from {source}."
    )


def dev_draft(source, directory, *names):
    tag = "dev-draft"
    if set(names) not in ({APPIMAGE}, {APPIMAGE, FLATPAK_BUNDLE}):
        raise ValueError("Unexpected development draft asset set")
    if api("git/ref/heads/dev")["object"]["sha"] != source:
        print("A newer dev revision is available.")
        return
    tag_check = subprocess.run(["git", "ls-remote", "--exit-code", "origin", f"refs/tags/{tag}"])
    if tag_check.returncode != 2:
        raise ValueError("Could not verify that dev-draft has no Git tag")

    path = Path(directory).resolve()
    hashes = asset_hashes(path, names)
    drafts = sorted(
        (row for row in rows("releases?per_page=100") if row["tag_name"] == tag
         or (row["tag_name"].startswith("untagged-") and is_ci_dev_draft(row))),
        key=lambda row: row["id"],
    )
    if any(not row["draft"] or row["prerelease"] for row in drafts):
        raise ValueError("The development release must be an unpublished draft")
    for duplicate in drafts[1:]:
        if duplicate["assets"] or not is_ci_dev_draft(duplicate):
            raise ValueError("Unexpected duplicate development draft")

    notes = f"Verified development build from {source}."
    release = drafts[0] if drafts else api(
        "releases", "--method", "POST", "-f", f"tag_name={tag}", "-f", f"target_commitish={source}",
        "-f", "name=Tenka development build", "-f", f"body={notes}", "-F", "draft=true",
    )
    release_path = f"releases/{release['id']}"
    upload_assets(release, path, hashes)
    for asset in release["assets"]:
        if asset["name"] not in hashes:
            command("gh", "api", "--method", "DELETE", endpoint(f"releases/assets/{asset['id']}"))
    verify_assets(api(release_path), hashes)
    for duplicate in drafts[1:]:
        command("gh", "api", "--method", "DELETE", endpoint(f"releases/{duplicate['id']}"))
    updated = api(release_path, "--method", "PATCH", "-f", f"tag_name={tag}",
                  "-f", f"target_commitish={source}", "-f", f"body={notes}")
    if (updated["tag_name"] != tag or not updated["draft"] or updated["prerelease"]
            or updated["target_commitish"] != source):
        raise ValueError("Unexpected development draft source or channel")


def publish(mode, source, version, release_date, directory):
    refresh()
    tag = f"v{version}"
    path = Path(directory).resolve()
    hashes = stable_asset_hashes(path)
    target = retain_and_stamp_main(mode, source, tag, release_date)
    release = next((row for row in rows("releases?per_page=100") if row["tag_name"] == tag), None)
    if release is None:
        release = api("releases", "--method", "POST", "-f", f"tag_name={tag}",
                      "-f", f"target_commitish={target}", "-f", f"name=Tenka {tag}",
                      "-F", "generate_release_notes=true", "-F", "draft=true")
    release_path = f"releases/{release['id']}"
    if release["tag_name"] != tag or release["prerelease"] or release["target_commitish"] != target:
        raise ValueError("Unexpected release source or channel")

    if release["draft"]:
        upload_assets(release, path, hashes)
    verify_assets(api(release_path), hashes)
    if release["draft"]:
        api(release_path, "--method", "PATCH", "-F", "draft=false", "-f", "make_latest=true")
    finalize(mode, version, release_date)


def finalize(mode, version, release_date):
    tag = f"v{version}"
    git("fetch", "origin", "main", "--tags")
    if api("releases/latest")["tag_name"] != tag:
        raise ValueError(f"{tag} is no longer GitHub Latest")
    if mode == "weekly":
        git("push", "origin", f"{tag}^{{commit}}:refs/tags/{PUBLISHED}/{release_date}/{tag}")
    mark_flatpak_published(version)


def mark_flatpak_published(version):
    git("fetch", "origin", "main")
    git("switch", "--detach", "origin/main")
    if git("show", "HEAD:VERSION") != version:
        raise ValueError("main no longer tracks the just-published stable release")
    readme = Path("README.md")
    text = readme.read_text()
    supported = text.replace("| Flatpak | ❌ | ❌ |", "| Flatpak | ✅ | ❌ |", 1)
    supported = supported.replace("| Flatpak | ❌ | ❌ |", "| Flatpak | ✅ | ✅ |", 1)
    if supported == text:
        return
    readme.write_text(supported)
    git("add", "README.md")
    git("-c", "user.name=github-actions[bot]", "-c",
        "user.email=41898282+github-actions[bot]@users.noreply.github.com",
        "commit", "-m", "Add verified Flatpak support to the README")
    git("push", "origin", f"HEAD:{MAIN}")


if __name__ == "__main__":
    operation, *args = sys.argv[1:]
    if operation == "plan":
        plan(*args)
    elif operation == "version":
        set_version(*args)
    elif operation == "publish":
        publish(*args)
    elif operation == "backfill-source":
        backfill_source(*args)
    elif operation == "backfill-flatpak":
        backfill_flatpak(*args)
    elif operation == "dev-draft":
        dev_draft(*args)
    elif operation == "finalize":
        finalize(*args)
    else:
        raise ValueError(f"Unknown release operation {operation}")
