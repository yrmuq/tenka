import importlib.util
import unittest
from pathlib import Path


def load(name):
    source = Path(__file__).with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(name, source)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


weekly = load("weekly-prerelease")
channel = load("update-prerelease-channel")
security = load("security-report")
triage = load("triage-security")


class ReleasePolicy(unittest.TestCase):
    def test_late_schedule_keeps_the_friday_snapshot_and_reuses_allocation(self):
        cutoff = weekly.friday(weekly.utc("2026-12-05T01:00:00Z"))
        changes = [
            {"ref": weekly.BRANCH, "timestamp": timestamp, "before": before, "after": after}
            for timestamp, before, after in (
                ("2026-12-04T17:01:00Z", "weekly", "late"),
                ("2026-12-04T16:59:00Z", "old", "weekly"),
                ("2026-11-27T16:30:00Z", "start", "old"),
            )
        ]
        self.assertEqual(weekly.choose(changes, "late", cutoff), "weekly")
        previous = "tenka-prerelease/2026-11-27/v0.4.5"
        allocated = "tenka-prerelease/2026-12-04/v0.4.6"
        self.assertEqual(weekly.allocate({previous}, "0.4", cutoff), ("v0.4.6", allocated))
        self.assertEqual(weekly.allocate({previous, allocated, "v0.4.7"}, "0.4", cutoff), ("v0.4.6", allocated))
        self.assertIsNone(weekly.choose(changes[2:], "old", cutoff))

    def test_channel_selects_the_highest_version_with_uploaded_assets(self):
        def release(tag, prerelease, draft=False):
            return {
                "tag_name": tag, "prerelease": prerelease, "draft": draft,
                "assets": [{"name": name, "state": "uploaded"} for name in (channel.APPIMAGE, "SHA256SUMS")],
            }
        releases = [release("v0.4.12", True), release("v0.5.0", False), release("v0.5.2", True, True)]
        self.assertEqual(channel.choose(releases)[1], "v0.5.0")
        releases.append(release("v0.5.1", True))
        self.assertEqual(channel.choose(releases)[1], "v0.5.1")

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


if __name__ == "__main__":
    unittest.main()
