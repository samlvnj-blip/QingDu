from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile


ROOT = Path(__file__).resolve().parents[1]
LICENSE_SOURCE = ROOT / "LICENSE"
if not LICENSE_SOURCE.is_file():
    LICENSE_SOURCE = ROOT / "scripts/public-snapshot-templates/LICENSE"
APPROVED_ICON_SOURCE = ROOT / "assets/brand/qingdu-icon-source.png"
SPEC = importlib.util.spec_from_file_location("check_public_snapshot", ROOT / "scripts/check-public-snapshot.py")
CHECKER = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(CHECKER)
RELEASE_SPEC = importlib.util.spec_from_file_location("check_public_release", ROOT / "scripts/check-public-release.py")
RELEASE_CHECKER = importlib.util.module_from_spec(RELEASE_SPEC)
assert RELEASE_SPEC and RELEASE_SPEC.loader
RELEASE_SPEC.loader.exec_module(RELEASE_CHECKER)
INVENTORY_SPEC = importlib.util.spec_from_file_location(
    "generate_dependency_license_inventory", ROOT / "scripts/generate-dependency-license-inventory.py"
)
INVENTORY = importlib.util.module_from_spec(INVENTORY_SPEC)
assert INVENTORY_SPEC and INVENTORY_SPEC.loader
INVENTORY_SPEC.loader.exec_module(INVENTORY)
SBOM_SPEC = importlib.util.spec_from_file_location("generate_public_sbom", ROOT / "scripts/generate-public-sbom.py")
SBOM = importlib.util.module_from_spec(SBOM_SPEC)
assert SBOM_SPEC and SBOM_SPEC.loader
SBOM_SPEC.loader.exec_module(SBOM)


class PublicSnapshotSecurityTests(unittest.TestCase):
    def test_reviewed_cargo_attribution_requires_exact_archive_hash_and_vcs_revision(self):
        audit_path = ROOT / "licenses/dependency-attribution-audit.json"
        if not audit_path.is_file():
            audit_path = ROOT / "scripts/public-snapshot-templates/licenses/dependency-attribution-audit.json"
        audit = json.loads(audit_path.read_text(encoding="utf-8"))
        record = next(item for item in audit["cargo"] if item["name"] == "alloc-stdlib")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            evidence = record["license_evidence"]
            destination = root / evidence
            destination.parent.mkdir(parents=True)
            evidence_source = ROOT / evidence
            if not evidence_source.is_file():
                evidence_source = ROOT / "scripts/public-snapshot-templates" / evidence
            destination.write_bytes(evidence_source.read_bytes())
            package_root = root / "registry" / "alloc-stdlib"
            package_root.mkdir(parents=True)
            manifest = package_root / "Cargo.toml"
            manifest.write_text("[package]\nname='alloc-stdlib'\nversion='0.3.0'\n", encoding="utf-8")
            (package_root / ".cargo_vcs_info.json").write_text(
                json.dumps({"git": {"sha1": record["commit"]}, "path_in_vcs": record["path"]}),
                encoding="utf-8",
            )
            package = {"name": record["name"], "version": record["version"], "manifest_path": str(manifest)}
            self.assertIsNotNone(SBOM.cargo_audit_match(root, package, record["checksum"], audit))
            self.assertIsNone(SBOM.cargo_audit_match(root, package, "0" * 64, audit))
            (package_root / ".cargo_vcs_info.json").write_text(
                json.dumps({"git": {"sha1": "0" * 40}, "path_in_vcs": record["path"]}),
                encoding="utf-8",
            )
            self.assertIsNone(SBOM.cargo_audit_match(root, package, record["checksum"], audit))

    def test_npm_sbom_selects_locked_native_cli_for_each_target(self):
        lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
        darwin = lock["packages"]["node_modules/@tauri-apps/cli-darwin-arm64"]
        windows = lock["packages"]["node_modules/@tauri-apps/cli-win32-x64-msvc"]
        self.assertTrue(SBOM.npm_entry_matches_target(darwin, "aarch64-apple-darwin"))
        self.assertFalse(SBOM.npm_entry_matches_target(darwin, "x86_64-pc-windows-msvc"))
        self.assertTrue(SBOM.npm_entry_matches_target(windows, "x86_64-pc-windows-msvc"))
        self.assertFalse(SBOM.npm_entry_matches_target(windows, "aarch64-apple-darwin"))

    def test_cargo_metadata_is_decoded_as_utf8_on_all_platforms(self):
        metadata = {
            "workspace_members": [],
            "packages": [{"id": "pkg", "name": "livre", "version": "1.0.0", "license": "MIT"}],
            "label": "São",
        }
        output = json.dumps(metadata, ensure_ascii=False)
        with patch.object(INVENTORY.subprocess, "run", return_value=SimpleNamespace(stdout=output)) as run:
            INVENTORY.cargo_packages(ROOT)
            self.assertEqual(run.call_args.kwargs["encoding"], "utf-8")
        with patch.object(SBOM.subprocess, "run", return_value=SimpleNamespace(stdout=output)) as run:
            self.assertEqual(SBOM.cargo_metadata(ROOT, "all")["label"], "São")
            self.assertEqual(run.call_args.kwargs["encoding"], "utf-8")

    def test_rejects_private_ip_and_personal_home_path(self):
        private_ip = b"server=http://192.168." + b"20.4:8080"
        personal_path = b"file=/Users/" + b"alice/Library/data"
        self.assertTrue(CHECKER.scan_bytes(private_ip, "x"))
        self.assertTrue(CHECKER.scan_bytes(personal_path, "x"))
        self.assertEqual(CHECKER.scan_bytes(b"http://192.0.2.4 and /opt/app", "x"), [])

    def test_allows_only_known_public_hidden_paths(self):
        self.assertIsNone(CHECKER.validate_relative_path(".gitignore"))
        self.assertIsNone(CHECKER.validate_relative_path(".gitattributes"))
        self.assertIsNone(CHECKER.validate_relative_path(".github/workflows/ci.yml"))
        self.assertEqual(CHECKER.validate_relative_path(".env"), "unapproved hidden path")
        self.assertEqual(CHECKER.validate_relative_path("docs/research/private.md"), "private or build-only path")

    def test_packaged_upstream_notices_allow_public_contact_emails_but_still_scan_secrets(self):
        notice = b"Copyright upstream author <maintainer@" + b"upstream.example.org>"
        self.assertEqual(CHECKER._scan_public_file(notice, "licenses/dependencies/example/LICENSE"), [])
        private = b"http://192.168." + b"5.60"
        self.assertTrue(CHECKER._scan_public_file(private, "licenses/dependencies/example/LICENSE"))

    def test_bundled_generated_licenses_do_not_change_reviewed_source_manifest(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "README.md"
            source.write_text("synthetic", encoding="utf-8")
            import hashlib
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            (root / "PUBLIC_FILE_MANIFEST.sha256").write_text(f"{digest}  README.md\n", encoding="utf-8")
            bundled = root / "src-tauri/resources/licenses/dependencies/example"
            bundled.mkdir(parents=True)
            (bundled / "LICENSE").write_text("upstream license", encoding="utf-8")
            self.assertEqual(CHECKER.verify_hash_manifest(root), [])

    def test_does_not_treat_retina_icon_filename_as_email(self):
        self.assertEqual(CHECKER.scan_bytes(b"src-tauri/icons/128x128@2x.png", "x"), [])

    def test_rejects_symlink_and_git_history_in_snapshot(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "README.md").write_text("synthetic", encoding="utf-8")
            (root / ".git").mkdir()
            self.assertTrue(any("private Git history" in issue for issue in CHECKER.scan_tree(root)))
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "README.md").symlink_to("/etc/passwd")
            self.assertTrue(any("symlink" in issue for issue in CHECKER.scan_tree(root)))

    def test_archive_traversal_is_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            archive_path = Path(temp) / "bad.zip"
            with zipfile.ZipFile(archive_path, "w") as archive:
                archive.writestr("../escape.txt", "synthetic")
            issues = CHECKER.validate_archive(archive_path, "tests/fixtures/bad.zip")
            self.assertTrue(any("path traversal" in issue for issue in issues))

    def test_public_release_gate_accepts_exact_approved_mit_notice(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "LICENSE").write_bytes(LICENSE_SOURCE.read_bytes())
            issues = []
            RELEASE_CHECKER.validate_mit_license(root, issues)
            self.assertEqual(issues, [])

    def test_public_release_gate_accepts_approved_icon_family(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "assets/brand/qingdu-icon-source.png"
            source.parent.mkdir(parents=True)
            source.write_bytes(APPROVED_ICON_SOURCE.read_bytes())
            icon_root = root / "src-tauri/icons"
            icon_root.mkdir(parents=True)
            for name in ("icon.png", "icon.ico", "icon.icns", "32x32.png", "64x64.png", "128x128.png", "128x128@2x.png"):
                (icon_root / name).write_bytes((ROOT / "src-tauri/icons" / name).read_bytes())
            config = root / "src-tauri/tauri.conf.json"
            config.write_text(json.dumps({"bundle": {"icon": ["icons/32x32.png", "icons/64x64.png", "icons/128x128.png",
                                                                       "icons/128x128@2x.png", "icons/icon.icns",
                                                                       "icons/icon.ico"]}}), encoding="utf-8")
            provenance = root / "ASSET_PROVENANCE.md"
            provenance.write_text(
                f"Approved artwork SHA-256: `{RELEASE_CHECKER.APPROVED_ICON_SHA256}`\n", encoding="utf-8"
            )
            issues = []
            RELEASE_CHECKER.validate_icon(root, issues)
            self.assertEqual(issues, [])

    def test_public_release_gate_rejects_unapproved_icon_source(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "assets/brand/qingdu-icon-source.png"
            source.parent.mkdir(parents=True)
            source.write_bytes(b"not the approved artwork")
            issues = []
            RELEASE_CHECKER.validate_icon(root, issues)
            self.assertTrue(any("source hash does not match" in issue for issue in issues))


if __name__ == "__main__":
    unittest.main()
