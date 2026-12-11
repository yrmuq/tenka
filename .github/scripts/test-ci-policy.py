import hashlib
import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


def load(name):
    source = Path(__file__).with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(name, source)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


release = load("release")
security = load("security-report")
triage = load("triage-security")
dependencies = load("dependency-policy")


class ReleasePolicy(unittest.TestCase):
    def test_dev_draft_preserves_original_id_and_removes_empty_ci_duplicate(self):
        source = "a" * 40
        canonical = {
            "id": 42, "tag_name": "untagged-test", "draft": True, "prerelease": False, "assets": [],
            "name": "Tenka development build", "author": {"login": "github-actions[bot]"},
            "target_commitish": source, "body": f"Verified development build from {source}.",
        }
        duplicate = {**canonical, "id": 43, "tag_name": "dev-draft"}
        with (
            patch.object(release.subprocess, "run") as git,
            patch.object(release, "rows", return_value=[duplicate, canonical]),
            patch.object(release, "api", side_effect=[
                {"object": {"sha": source}}, canonical, {**canonical, "tag_name": "dev-draft"},
            ]) as api,
            patch.object(release, "asset_hashes"),
            patch.object(release, "upload_assets") as upload,
            patch.object(release, "verify_assets"),
            patch.object(release, "command") as command,
            patch.dict(release.os.environ, {"GITHUB_REPOSITORY": "example/tenka"}),
        ):
            git.return_value.returncode = 2
            release.dev_draft(source, ".", release.APPIMAGE)

            self.assertEqual(upload.call_args.args[0], canonical)
            self.assertEqual(api.call_args.args[:5], ("releases/42", "--method", "PATCH", "-f", "tag_name=dev-draft"))
            command.assert_called_once_with("gh", "api", "--method", "DELETE", "repos/example/tenka/releases/43")

    def test_dev_draft_rejects_checksum_sidecars_before_touching_github(self):
        with patch.object(release, "api") as api:
            with self.assertRaisesRegex(ValueError, "Unexpected development draft asset set"):
                release.dev_draft("source", ".", release.APPIMAGE, "SHA256SUMS")
            api.assert_not_called()

    def test_publication_uses_draft_id_and_keeps_verified_assets_on_retry(self):
        names = ("Tenka-x86_64.AppImage", "Tenka-x86_64.AppImage.zsync", "Tenka.flatpakref", "Tenka-x86_64.flatpak")
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            for name in names:
                (path / name).write_text(name)

            def digest(name):
                return hashlib.sha256((path / name).read_bytes()).hexdigest()

            (path / "SHA256SUMS").write_text("".join(f"{digest(name)}  {name}\n" for name in names))
            names += ("SHA256SUMS",)
            uploaded = [
                {"name": name, "state": "uploaded", "digest": f"sha256:{digest(name)}"}
                for name in names
            ]
            draft = {
                "id": 42, "tag_name": "v0.7.0", "target_commitish": "target",
                "draft": True, "prerelease": False, "assets": [],
                "upload_url": "https://uploads.github.com/repos/example/tenka/releases/42/assets{?name,label}",
            }
            verified = {**draft, "assets": uploaded}
            real_command = release.command

            for attempt, existing in (("create", []), ("retry", [{**draft, "assets": uploaded[:1]}])):
                with (
                    self.subTest(attempt=attempt),
                    patch.object(release, "refresh"),
                    patch.object(release, "retain_and_stamp_main", return_value="target"),
                    patch.object(release, "rows", return_value=existing) as list_releases,
                    patch.object(release, "api", side_effect=[verified, {}] if existing else [draft, verified, {}]) as api,
                    patch.object(release, "finalize") as finalize,
                    patch.object(release, "command") as command,
                ):
                    command.side_effect = lambda *args: real_command(*args) if args[0] == "sha256sum" else ""
                    release.publish("feature", "source", "0.7.0", "2026-12-11", directory)

                    list_releases.assert_called_once_with("releases?per_page=100")
                    self.assertEqual(api.call_args_list[-2].args, ("releases/42",))
                    api.assert_called_with("releases/42", "--method", "PATCH", "-F", "draft=false", "-f", "make_latest=true")
                    sent = {call.args[4] for call in command.call_args_list if call.args[0] == "gh"}
                    expected = names[1:] if existing else names
                    upload = draft["upload_url"].split("{", 1)[0]
                    self.assertEqual(sent, {f"{upload}?name={name}" for name in expected})
                    finalize.assert_called_once_with("feature", "0.7.0", "2026-12-11")

    def test_late_schedule_keeps_the_friday_snapshot_and_reuses_allocation(self):
        cutoff = release.friday(release.date("2026-12-05T01:00:00Z"))
        history = [
            {"ref": release.MAIN, "timestamp": timestamp, "before": before, "after": after}
            for timestamp, before, after in (
                ("2026-12-04T17:01:00Z", "weekly", "late"),
                ("2026-12-04T16:59:00Z", "old", "weekly"),
                ("2026-11-27T16:30:00Z", "start", "old"),
            )
        ]
        self.assertEqual(release.cutoff_tip(history, "late", cutoff), "weekly")
        previous = "tenka-weekly/2026-11-27/v0.4.5"
        allocated = "tenka-weekly/2026-12-04/v0.4.6"
        self.assertEqual(release.allocate({previous}, "0.4", cutoff), ("v0.4.6", allocated))
        self.assertEqual(release.allocate({previous, allocated, "v0.4.7"}, "0.4", cutoff), ("v0.4.6", allocated))

    def test_flatpak_backfill_preserves_appimage_and_retires_legacy_reference(self):
        source = "a" * 40
        hashes = {name: f"sha256:{name}" for name in release.STABLE_ASSETS}
        legacy = "io.github.yrmuq.tenka.flatpakref"
        image_assets = (release.APPIMAGE, f"{release.APPIMAGE}.zsync")
        previous = [
            {"name": name, "digest": hashes[name]} for name in image_assets
        ] + [{"id": 43, "name": legacy, "digest": hashes[release.FLATPAK_REF]}]
        old = {"id": 42, "target_commitish": "target", "assets": previous}
        with (
            patch.object(release, "git", return_value=source),
            patch.object(release, "latest_for_backfill", side_effect=[old, old]),
            patch.object(release, "api", return_value=old),
            patch.object(release, "stable_asset_hashes", return_value=hashes),
            patch.object(release, "verify_assets") as verify,
            patch.object(release, "upload_assets") as upload,
            patch.object(release, "command") as command,
            patch.dict(release.os.environ, {"GITHUB_REPOSITORY": "example/tenka"}),
        ):
            release.backfill_flatpak("v0.7.0", source, ".")
            self.assertEqual(set(upload.call_args.args[2]), release.STABLE_ASSETS - set(image_assets))
            verify.assert_any_call(old, {**hashes, legacy: hashes[release.FLATPAK_REF]})
            verify.assert_called_with(old, hashes)
            command.assert_called_once_with("gh", "api", "--method", "DELETE", "repos/example/tenka/releases/assets/43")

    def test_major_dependency_changes_require_review(self):
        installed = {("demo", "registry", "1.2.3")}
        self.assertFalse(dependencies.contains_major(installed, {("demo", "registry", "1.3.0")}))
        self.assertTrue(dependencies.contains_major(installed, {("demo", "registry", "2.0.0")}))
        previous = "uses: actions/something@" + "0" * 40 + " # v4.0.0"
        self.assertTrue(dependencies.action_change_safe(previous, previous.replace("0" * 40, "1" * 40)))
        self.assertFalse(dependencies.action_change_safe(previous, previous.replace("v4.", "v5.")))

    def test_only_applicable_high_severity_released_fixes_block(self):
        result = {
            "Type": "cargo", "Target": "Cargo.lock", "Packages": [{"Name": "demo"}],
            "Vulnerabilities": [
                {"VulnerabilityID": advisory, "PkgName": package, "InstalledVersion": "1.0.0",
                 "FixedVersion": fix, "Severity": severity}
                for advisory, package, fix, severity in (
                    ("RUSTSEC-2026-0001", "demo", "1.0.1", "HIGH"),
                    ("RUSTSEC-2026-0002", "demo", "1.0.2", "CRITICAL"),
                    ("RUSTSEC-2026-0003", "demo", "1.0.1", "MEDIUM"),
                    ("RUSTSEC-2026-0004", "windows-only", "1.0.1", "HIGH"),
                )
            ],
        }
        meta = {"resolve": {"nodes": [{"id": "demo"}]}, "packages": [
            {"id": "demo", "name": "demo", "version": "1.0.0",
             "source": "registry+https://github.com/rust-lang/crates.io-index"}
        ]}
        rows = security.classify({"Results": [result]}, meta, lambda _, v: v == "1.0.1")
        self.assertEqual([row["advisory"] for row in rows if row["blocks"]], ["RUSTSEC-2026-0001"])
        self.assertTrue(triage.in_range("1.0.0", ">= 1.0.0, < 1.0.1"))
        self.assertFalse(triage.in_range("1.0.1", ">= 1.0.0, < 1.0.1"))


    @unittest.skipUnless(shutil.which("trivy") and shutil.which("yq"), "requires CI scanner tools")
    def test_native_waiver_scope_and_expiration(self):
        advisory = "RUSTSEC-2000-0001"
        item = {"VulnerabilityID": advisory, "PkgName": "demo", "InstalledVersion": "1.0.0",
                "FixedVersion": "1.1.0", "Severity": "HIGH", "Status": "fixed"}
        raw = {"SchemaVersion": 2, "ArtifactName": "test", "ArtifactType": "filesystem", "Results": [
            {"Type": "cargo", "Class": "lang-pkgs", "Target": target, "Vulnerabilities": [item]}
            for target in ("Cargo.lock", "other/Cargo.lock")
        ]}
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory)
            (report / "trivy.json").write_text(json.dumps(raw))
            waiver = report / ".trivyignore.yaml"
            waiver.write_text("vulnerabilities:\n" + "".join(
                f"  - id: {advisory}\n"
                f"    paths: [{path}]\n"
                f"    statement: Test scoped waiver\n"
                f"    expired_at: {date}\n"
                for path, date in (
                    ("Cargo.lock", "2099-01-01"), ("Cargo.lock", "2000-01-01"),
                    ("absent/Cargo.lock", "2099-01-01"),
                )
            ))
            matches = security.waiver_matches(report, waiver)
        self.assertEqual([keys for _, keys in matches], [
            {("Cargo.lock", advisory, "demo", "1.0.0")}, set(), set(),
        ])


if __name__ == "__main__":
    unittest.main()
