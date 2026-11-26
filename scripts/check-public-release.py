#!/usr/bin/env python3
"""Fail closed unless a public source snapshot is suitable for publication review."""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("public_snapshot_checker", ROOT / "scripts/check-public-snapshot.py")
assert SPEC and SPEC.loader
CHECKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECKER)
APPROVED_ICON_SHA256 = "ed2844db17862a7ba336e44708b8fd33e132a1fd0b44a33610a6608da318b787"
APPROVED_MIT_SHA256 = "8d74a196e2fd49efd84cc6f6dffa5f636662899e5d3063a09a2a500eda1c4661"
UNRAR_LICENSE_SHA256 = "6ecc1687808b7d66b24f874755abfed7464d9751ed0001cd4e8e5d9bf397ff8a"
REQUIRED_FILES = {
    "README.md", "README_EN.md", "LICENSE", "THIRD_PARTY_NOTICES.md", "CONTRIBUTING.md",
    "SECURITY.md", "CODE_OF_CONDUCT.md", "CHANGELOG.md", "ROADMAP.md", "ASSET_PROVENANCE.md",
    "assets/brand/qingdu-icon-source.png", "src-tauri/icons/icon.png", "src-tauri/icons/icon.ico",
    "src-tauri/icons/icon.icns", "src-tauri/icons/32x32.png", "src-tauri/icons/64x64.png",
    "src-tauri/icons/128x128.png",
    "src-tauri/icons/128x128@2x.png",
    "docs/public/INSTALL.md", "docs/public/DEVELOPMENT.md", ".github/workflows/ci.yml",
    "scripts/check-public-snapshot.py", "scripts/check-public-release.py", "scripts/generate-public-sbom.py",
    "scripts/generate-dependency-license-inventory.py", "licenses/UNRAR-license.txt",
    "licenses/dependency-attribution-audit.json",
    "licenses/upstream/alloc-stdlib-0.3.0-LICENSE.txt",
    "licenses/upstream/objc2-0.6.5-LICENSE.md",
    "licenses/upstream/tauri-LICENSE-MIT.txt",
    "licenses/upstream/tauri-LICENSE-APACHE-2.0.txt",
    "licenses/upstream/unrar.rs-LICENSE-MIT.txt",
    "licenses/upstream/unrar.rs-LICENSE-APACHE.txt",
    "licenses/upstream/webview2-rs-LICENSE.txt",
    "licenses/spdx/README.md", "SOURCE_MAP.md",
}


def file_sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_hash_manifest(root: Path) -> set[str]:
    path = root / "PUBLIC_FILE_MANIFEST.sha256"
    if not path.is_file():
        return set()
    files = set()
    for line in path.read_text(encoding="utf-8").splitlines():
        digest, sep, relative = line.partition("  ")
        if not sep or not re.fullmatch(r"[0-9a-f]{64}", digest):
            return set()
        files.add(relative)
    return files


def validate_mit_license(root: Path, issues: list[str]) -> None:
    license_path = root / "LICENSE"
    if not license_path.is_file():
        issues.append("root LICENSE is missing")
        return
    text = license_path.read_text(encoding="utf-8")
    must_contain = [
        "MIT License", "Copyright (c) 2026 滁州安控云科技",
        "Permission is hereby granted, free of charge",
        "The above copyright notice and this permission notice shall be included",
        'THE SOFTWARE IS PROVIDED "AS IS"',
    ]
    if any(item not in text for item in must_contain) or "[YEAR]" in text or "[CONFIRMED" in text:
        issues.append("root LICENSE is not the approved MIT text/copyright notice")
    if file_sha(license_path) != APPROVED_MIT_SHA256:
        issues.append("root LICENSE differs from the approved standard MIT text")


def validate_versions(root: Path, issues: list[str]) -> None:
    try:
        package = json.loads((root / "package.json").read_text(encoding="utf-8"))
        package_lock = json.loads((root / "package-lock.json").read_text(encoding="utf-8"))
        tauri = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        core = tomllib.loads((root / "crates/qingdu-core/Cargo.toml").read_text(encoding="utf-8"))["package"]
        reader = tomllib.loads((root / "src-tauri/Cargo.toml").read_text(encoding="utf-8"))["package"]
        lock_root = package_lock["packages"][""]
    except (OSError, KeyError, json.JSONDecodeError, tomllib.TOMLDecodeError) as error:
        issues.append(f"version/license metadata could not be parsed ({type(error).__name__})")
        return
    versions = {package.get("version"), package_lock.get("version"), lock_root.get("version"), tauri.get("version"),
                core.get("version"), reader.get("version")}
    if len(versions) != 1 or None in versions:
        issues.append("package, lockfile, Cargo, or Tauri versions do not match")
    for name, value in (("package.json", package.get("license")), ("package-lock root", lock_root.get("license")),
                        ("qingdu-core Cargo package", core.get("license")),
                        ("qingdu-reader Cargo package", reader.get("license"))):
        if value != "MIT":
            issues.append(f"{name} license metadata is not MIT")


def validate_sbom_and_licenses(root: Path, issues: list[str]) -> None:
    candidates = sorted(root.glob("release/legal/**/SBOM.spdx.json"))
    if not candidates:
        issues.append("target-specific SPDX SBOM is missing")
    for path in candidates:
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            issues.append(f"invalid SPDX JSON: {path.relative_to(root)}")
            continue
        if data.get("spdxVersion") != "SPDX-2.3":
            issues.append(f"unsupported SPDX version in {path.relative_to(root)}")
        if not any(p.get("name") == "RARLAB UnRAR source (vendored by unrar_sys)"
                   and p.get("licenseDeclared") == "LicenseRef-RARLAB-UnRAR" for p in data.get("packages", [])):
            issues.append(f"SBOM lacks distinct UnRAR license entry: {path.relative_to(root)}")
        if not any(p.get("name") == "RARLAB UnRAR source (vendored by unrar_sys)" and p.get("versionInfo") == "0.5.8"
                   for p in data.get("packages", [])):
            issues.append(f"SBOM UnRAR version does not match the reviewed lock: {path.relative_to(root)}")
    unrar = root / "licenses/UNRAR-license.txt"
    if not unrar.is_file() or unrar.stat().st_size < 500:
        issues.append("full locked UnRAR license text is missing")
    elif file_sha(unrar) != UNRAR_LICENSE_SHA256:
        issues.append("UnRAR 0.5.8 license text differs from reviewed upstream content")
    unresolved = list(root.glob("release/legal/**/UNRESOLVED-LICENSE-TEXTS.md"))
    if not unresolved:
        issues.append("dependency attribution resolution report is missing")
    for path in unresolved:
        text = path.read_text(encoding="utf-8")
        if "- Cargo " in text or "- npm " in text:
            issues.append(f"unresolved upstream notices remain: {path.relative_to(root)}")
    audit_path = root / "licenses/dependency-attribution-audit.json"
    if not audit_path.is_file():
        issues.append("reviewed upstream dependency attribution manifest is missing")
    else:
        try:
            audit = json.loads(audit_path.read_text(encoding="utf-8"))
            if audit.get("schema") != 1:
                raise ValueError("unsupported schema")
            for item in audit.get("cargo", []) + audit.get("npm", []):
                evidence = [value.strip() for value in item["license_evidence"].split(";")]
                hashes = [value.strip() for value in item["evidence_sha256"].split(";")]
                if len(evidence) != len(hashes):
                    raise ValueError(f"evidence hash count mismatch for {item.get('name')}")
                for relative, expected in zip(evidence, hashes):
                    target = root / relative
                    if not target.is_file() or target.is_symlink() or file_sha(target) != expected:
                        raise ValueError(f"upstream license evidence hash mismatch: {relative}")
        except (OSError, KeyError, ValueError, json.JSONDecodeError) as error:
            issues.append(f"reviewed upstream dependency attribution manifest is invalid ({error})")
    attribution_reports = list(root.glob("release/legal/**/DEPENDENCY-ATTRIBUTION-AUDIT.md"))
    if not attribution_reports:
        issues.append("generated dependency attribution audit report is missing")
    for path in attribution_reports:
        text = path.read_text(encoding="utf-8")
        if "not present in this target inventory" not in text and "matched" not in text:
            issues.append(f"generated dependency attribution report is malformed: {path.relative_to(root)}")
    legal_root = root / "release/legal"
    if legal_root.is_dir():
        for path in legal_root.rglob("*"):
            if path.is_symlink():
                issues.append(f"legal artifact contains a symlink: {path.relative_to(root)}")
            elif path.is_file():
                # Upstream license texts legitimately contain authors' public contact
                # emails. Continue checking secrets, private addresses, and home paths.
                issues.extend(issue for issue in CHECKER.scan_bytes(path.read_bytes(), path.relative_to(root).as_posix())
                              if "non-example email address" not in issue)
    for filename in ("THIRD_PARTY_NOTICES.md",):
        text = (root / filename).read_text(encoding="utf-8") if (root / filename).is_file() else ""
        if not text or "MIT-licensed" not in text or "independent" not in text:
            issues.append(f"{filename} does not clearly separate project and third-party licensing")
        if "DEPENDENCY-ATTRIBUTION-AUDIT.md" not in text:
            issues.append(f"{filename} does not identify the audited upstream attribution report")


def validate_icon(root: Path, issues: list[str]) -> None:
    icon = root / "src-tauri/icons/icon.png"
    if not icon.is_file():
        issues.append("generated app icon is missing")
    source = root / "assets/brand/qingdu-icon-source.png"
    if not source.is_file():
        issues.append("approved original product icon is missing")
    elif file_sha(source) != APPROVED_ICON_SHA256:
        issues.append("approved product icon source hash does not match the recorded approval")
    for relative in ("src-tauri/icons/icon.ico", "src-tauri/icons/icon.icns", "src-tauri/icons/32x32.png",
                     "src-tauri/icons/64x64.png",
                     "src-tauri/icons/128x128.png", "src-tauri/icons/128x128@2x.png"):
        if not (root / relative).is_file():
            issues.append(f"generated platform icon is missing: {relative}")
    try:
        config = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        configured = config.get("bundle", {}).get("icon", [])
        required_icons = {"icons/32x32.png", "icons/64x64.png", "icons/128x128.png",
                          "icons/128x128@2x.png", "icons/icon.icns", "icons/icon.ico"}
        if not required_icons.issubset(set(configured)):
            issues.append("Tauri bundle icon configuration omits required PNG, ICO, or ICNS resources")
        if not configured or any(not (root / "src-tauri" / item).is_file() for item in configured):
            issues.append("Tauri bundle icon configuration references missing assets")
    except (OSError, json.JSONDecodeError):
        issues.append("Tauri bundle icon configuration could not be checked")
    provenance = root / "ASSET_PROVENANCE.md"
    if provenance.is_file() and f"Approved artwork SHA-256: `{APPROVED_ICON_SHA256}`" not in provenance.read_text(encoding="utf-8"):
        issues.append("asset provenance has no approved artwork hash record")


def validate_actions(root: Path, issues: list[str]) -> None:
    workflow_root = root / ".github/workflows"
    if not workflow_root.is_dir():
        issues.append("pinned CI workflow is missing")
        return
    workflows = list(workflow_root.glob("*.yml")) + list(workflow_root.glob("*.yaml"))
    if not workflows:
        issues.append("no CI workflow found")
    for path in workflows:
        text = path.read_text(encoding="utf-8")
        if not re.search(r"(?m)^permissions:\s*\n\s+contents:\s*read\s*$", text):
            issues.append(f"workflow does not set minimal read-only contents permission: {path.relative_to(root)}")
        if "gh release create" in text or re.search(r"softprops/action-gh-release|ncipollo/release-action", text):
            issues.append(f"automatic release creation is forbidden in {path.relative_to(root)}")
        for uses in re.findall(r"(?m)^\s*-\s+uses:\s*([^\s#]+)", text):
            if not re.search(r"@[0-9a-f]{40}$", uses):
                issues.append(f"unpinned GitHub Action {uses} in {path.relative_to(root)}")


def validate_git_index(root: Path, snapshot_files: set[str], issues: list[str]) -> None:
    try:
        staged = subprocess.check_output(["git", "-C", str(root), "diff", "--cached", "--name-only", "-z"], text=False)
        staged_paths = [path.decode("utf-8", "surrogateescape") for path in staged.split(b"\0") if path]
        pending = subprocess.check_output(["git", "-C", str(root), "diff", "HEAD", "--name-only", "-z"], text=False)
        pending_paths = [path.decode("utf-8", "surrogateescape") for path in pending.split(b"\0") if path]
        untracked = subprocess.check_output(["git", "-C", str(root), "ls-files", "--others", "--exclude-standard", "-z"], text=False)
        untracked_paths = [path.decode("utf-8", "surrogateescape") for path in untracked.split(b"\0") if path]
        index = subprocess.check_output(["git", "-C", str(root), "ls-files", "--stage", "-z"], text=False)
    except (OSError, subprocess.CalledProcessError):
        issues.append("--git-index requires a Git checkout with a readable index")
        return
    indexed_paths: set[str] = set()
    for record in index.split(b"\0"):
        if not record:
            continue
        header, path_bytes = record.split(b"\t", 1)
        mode = header.split(b" ", 1)[0]
        path = path_bytes.decode("utf-8", "surrogateescape")
        indexed_paths.add(path)
        if mode in (b"120000", b"160000"):
            issues.append(f"Git index contains symlink or submodule: {path}")
    expected_index_paths = snapshot_files | {"PUBLIC_FILE_MANIFEST.sha256"}
    if indexed_paths != expected_index_paths:
        issues.append("tracked Git file set differs from the reviewed snapshot manifest")
    for path in sorted(set(staged_paths) | set(pending_paths) | set(untracked_paths)):
        path_issue = CHECKER.validate_relative_path(path)
        if path_issue:
            issues.append(f"staged path rejected: {path} ({path_issue})")
        if path not in snapshot_files | {"PUBLIC_FILE_MANIFEST.sha256"}:
            issues.append(f"pending path is outside the reviewed snapshot manifest: {path}")
        try:
            file_path = root / path
            if file_path.exists():
                if file_path.is_symlink() or not file_path.resolve(strict=True).is_relative_to(root):
                    issues.append(f"pending worktree file is a symlink or escapes root: {path}")
                else:
                    issues.extend(CHECKER.scan_bytes(file_path.read_bytes(), path))
            elif path in indexed_paths:
                issues.append(f"tracked snapshot file is missing from worktree: {path}")
        except OSError:
            issues.append(f"pending path could not be inspected: {path}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate_directory", type=Path)
    parser.add_argument("--git-index", action="store_true", help="also validate the staged file list when publishing from a Git checkout")
    parser.add_argument("--expected-tree-sha256", help="require the reviewed public source tree digest")
    parser.add_argument("--tag", help="require an exact release tag matching the source version")
    parser.add_argument("--commit-sha", help="require a full source commit SHA matching the Git checkout")
    parser.add_argument("--artifact", type=Path, help="optional installer or DMG to hash and verify")
    parser.add_argument("--artifact-sha256", help="expected SHA-256 for --artifact")
    args = parser.parse_args()
    root = args.candidate_directory.expanduser()
    if root.is_symlink():
        print("Publication gate: candidate directory cannot be a symlink", file=sys.stderr)
        return 1
    try:
        root = root.resolve(strict=True)
    except OSError:
        print("Publication gate: candidate directory is unavailable", file=sys.stderr)
        return 1
    issues = CHECKER.scan_tree(root, allow_git_checkout=args.git_index)
    manifest = root / "PUBLIC_FILE_MANIFEST.sha256"
    snapshot_files = load_hash_manifest(root)
    if not snapshot_files:
        issues.append("snapshot hash manifest is missing or malformed")
    missing = sorted(REQUIRED_FILES - snapshot_files)
    if missing:
        issues.append("reviewed file manifest misses: " + ", ".join(missing))
    if args.expected_tree_sha256:
        source_map = root / "SOURCE_MAP.md"
        digest_match = re.search(r"Source tree digest: SHA-256 `([0-9a-f]{64})`", source_map.read_text(encoding="utf-8")) if source_map.is_file() else None
        if not digest_match or digest_match.group(1) != args.expected_tree_sha256:
            issues.append("public source tree hash does not match the reviewed hash")
    validate_mit_license(root, issues)
    validate_versions(root, issues)
    validate_sbom_and_licenses(root, issues)
    validate_icon(root, issues)
    validate_actions(root, issues)
    if args.git_index:
        validate_git_index(root, snapshot_files, issues)
    if args.tag:
        version = json.loads((root / "package.json").read_text(encoding="utf-8"))["version"]
        if args.tag != f"v{version}":
            issues.append("release tag does not match the candidate version")
        if not args.commit_sha or not re.fullmatch(r"[0-9a-fA-F]{40}", args.commit_sha):
            issues.append("release tag validation requires a full --commit-sha")
        else:
            try:
                head = subprocess.check_output(["git", "-C", str(root), "rev-parse", "HEAD"], text=True).strip()
                tag_head = subprocess.check_output(["git", "-C", str(root), "rev-parse", f"{args.tag}^{{commit}}"], text=True).strip()
                if head != args.commit_sha.lower() or tag_head != head:
                    issues.append("build checkout, reviewed commit SHA, and release tag do not identify the same commit")
            except (OSError, subprocess.CalledProcessError):
                issues.append("release tag or Git checkout could not be verified")
    if args.artifact:
        artifact = args.artifact.expanduser()
        if not artifact.is_file() or artifact.is_symlink():
            issues.append("release artifact is missing or is a symlink")
        elif not args.artifact_sha256 or not re.fullmatch(r"[0-9a-fA-F]{64}", args.artifact_sha256):
            issues.append("artifact verification requires a 64-character --artifact-sha256")
        elif file_sha(artifact) != args.artifact_sha256.lower():
            issues.append("release artifact SHA-256 does not match the reviewed value")
    if issues:
        print("Publication gate: NO-GO", file=sys.stderr)
        for issue in sorted(set(issues)):
            print(f"- {issue}", file=sys.stderr)
        return 1
    print("Publication gate: GO — reviewed snapshot, licensing evidence, assets, versions, and staged file set passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
