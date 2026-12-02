import json
import os
import re
import subprocess
from datetime import datetime, time, timedelta, timezone
from pathlib import Path


VERSION = re.compile(r"v(\d+)\.(\d+)\.([1-9]\d*)")
ALLOCATION = "tenka-prerelease"
PUBLISHED = "tenka-prerelease-published"
BRANCH = "refs/heads/deps"
ZERO = "0" * 40


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def gh(endpoint, *options):
    return json.loads(command("gh", "api", endpoint, *options))


def utc(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00")).astimezone(timezone.utc)


def friday(now):
    day = now.date() - timedelta(days=(now.weekday() - 4) % 7)
    cutoff = datetime.combine(day, time(17), timezone.utc)
    return cutoff if cutoff <= now else cutoff - timedelta(days=7)


def choose(activities, current, cutoff):
    history = sorted(
        (row for row in activities if row["ref"] == BRANCH),
        key=lambda row: utc(row["timestamp"]),
        reverse=True,
    )
    if not history or history[0]["after"] != current:
        raise ValueError("GitHub activity has not caught up with deps")

    def at(moment):
        for update in history:
            if utc(update["timestamp"]) <= moment:
                return update["after"]
        return history[-1]["before"]

    tip = at(cutoff)
    if tip == ZERO or tip == at(cutoff - timedelta(days=7)):
        return None
    return tip


def allocate(tags, series, cutoff):
    prefix = f"{ALLOCATION}/{cutoff:%Y-%m-%d}/"
    reservations = [name for name in tags if name.startswith(prefix)]
    if reservations:
        if len(reservations) != 1:
            raise ValueError("More than one allocation record exists for this cutoff")
        record = reservations[0]
        version = record.removeprefix(prefix)
        if not VERSION.fullmatch(version) or not version.startswith(f"v{series}."):
            raise ValueError("The cutoff allocation belongs to another version series")
        return version, record

    versions = [VERSION.fullmatch(name.rsplit("/", 1)[-1]) for name in tags]
    patches = [
        int(match[3]) for match in versions
        if match and f"{match[1]}.{match[2]}" == series
    ]
    version = f"v{series}.{max(patches, default=0) + 1}"
    return version, prefix + version


def all_rows(endpoint):
    return [json.loads(row) for row in command("gh", "api", endpoint, "--paginate", "--jq", ".[]").splitlines()]


def main():
    repo = os.environ["GITHUB_REPOSITORY"]
    dry_run = os.environ.get("TENKA_WEEKLY_DRY_RUN") == "true"
    run = gh(f"repos/{repo}/actions/runs/{os.environ['GITHUB_RUN_ID']}")
    cutoff = friday(utc(run["created_at"]))
    history = all_rows(f"repos/{repo}/activity?ref=refs/heads/deps&direction=desc&per_page=100")
    current = gh(f"repos/{repo}/git/ref/heads/deps")["object"]["sha"]
    source = choose(history, current, cutoff)
    outputs = {"source": "", "version": "", "cutoff": cutoff.date().isoformat(), "published": "false"}
    if source:
        if not re.fullmatch(r"[a-f0-9]{40}", source):
            raise ValueError("Invalid source SHA from repository activity")
        subprocess.run(["git", "merge-base", "--is-ancestor", source, current], check=True)
        base = command("git", "show", f"{source}:VERSION")
        if not re.fullmatch(r"\d+\.\d+\.0", base):
            raise ValueError("The selected commit does not have a stable series")
        releases = all_rows(f"repos/{repo}/releases?per_page=100")
        tags = set(command("git", "tag", "--list").splitlines())
        tags.update(release["tag_name"] for release in releases)
        version, record = allocate(tags, base.rsplit(".", 1)[0], cutoff)
        if record in tags:
            if command("git", "rev-parse", f"refs/tags/{record}^{{commit}}") != source:
                raise ValueError("The allocated cutoff source differs from repository activity")
        elif not dry_run:
            subprocess.run(["git", "push", "origin", f"{source}:refs/tags/{record}"], check=True)
        published = f"{PUBLISHED}/{cutoff:%Y-%m-%d}/{version}" in tags or any(
            release["tag_name"] == version and not release["draft"]
            for release in releases
        )
        outputs.update(source=source, version=version[1:], published=str(published).lower())
        print(f"Cutoff {cutoff.isoformat()}, deps {source}, allocation {version}, published {published}")
    else:
        print(f"No change in deps between the two cutoffs ending {cutoff.isoformat()}.")
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        for key, value in outputs.items():
            print(f"{key}={value}", file=output)


if __name__ == "__main__":
    main()
