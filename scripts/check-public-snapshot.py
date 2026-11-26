#!/usr/bin/env python3
"""Fail closed on unsafe paths and common private data in a public snapshot."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path, PurePosixPath
import re
import stat
import sys
import zipfile

PRIVATE_IP = re.compile(
    rb"(?<![0-9])(?:10\.(?:[0-9]{1,3}\.){2}[0-9]{1,3}|"
    rb"192\.168\.(?:[0-9]{1,3}\.)[0-9]{1,3}|"
    rb"172\.(?:1[6-9]|2[0-9]|3[01])\.(?:[0-9]{1,3}\.)[0-9]{1,3})(?![0-9])"
)
HOME_PATH = re.compile(rb"/(?:Users|home)/[A-Za-z0-9._-]+")
EMAIL = re.compile(rb"[A-Za-z0-9._%+-]+@[A-Za-z][A-Za-z0-9.-]*\.[A-Za-z]{2,}")
SECRETS = [
    re.compile(rb"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"),
    re.compile(rb"gh[pousr]_[A-Za-z0-9]{20,}"),
    re.compile(rb"github_pat_[A-Za-z0-9_]{30,}"),
    re.compile(rb"AKIA[0-9A-Z]{16}"),
    re.compile(rb"(?i)bearer\s+[A-Za-z0-9._~-]{16,}"),
]
HIDDEN_DIR_ALLOWLIST = {".github"}
HIDDEN_GITHUB_FILES = {
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
    ".github/PULL_REQUEST_TEMPLATE.md",
    ".github/ISSUE_TEMPLATE/bug_report.yml",
    ".github/ISSUE_TEMPLATE/feature_request.yml",
}
FORBIDDEN_ROOTS = {
    ".git", "target", "node_modules", "release", ".codex", ".agents",
    "docs/tasks", "docs/plans", "docs/research", "docs/evidence", "docs/design",
}
EXPECTED_HIDDEN_ARCHIVE_ENTRIES = {
    ".hidden/hidden.png", "__MACOSX/._noise.png", ".DS_Store",
}
EXPECTED_OVERSIZE_FIXTURE = "tests/fixtures/epub/10-zip-bomb.epub"
SAFE_EMAIL_SUFFIXES = ("@example.invalid", "@example.com")
GENERATED_DIRS = {"target", "node_modules", "release", ".git", "__pycache__", "gen"}


def hidden_path_problem(relative: str) -> str | None:
    parts = PurePosixPath(relative).parts
    if relative in {".gitignore", ".gitattributes"}:
        return None
    if parts and parts[0] == ".github" and relative in HIDDEN_GITHUB_FILES:
        return None
    if any(part.startswith(".") for part in parts):
        return "unapproved hidden path"
    return None


def validate_relative_path(relative: str) -> str | None:
    path = PurePosixPath(relative)
    if path.is_absolute() or not path.parts or any(part in ("", ".", "..") for part in path.parts):
        return "absolute or traversing path"
    if path.parts[0] in FORBIDDEN_ROOTS or relative.startswith("docs/tasks/") \
            or relative.startswith("docs/plans/") or relative.startswith("docs/research/") \
            or relative.startswith("docs/evidence/") or relative.startswith("docs/design/"):
        return "private or build-only path"
    return hidden_path_problem(relative)


def scan_bytes(data: bytes, relative: str) -> list[str]:
    issues: list[str] = []
    if PRIVATE_IP.search(data):
        issues.append(f"{relative}: private IPv4 address")
    if HOME_PATH.search(data):
        issues.append(f"{relative}: personal absolute path")
    for match in EMAIL.finditer(data):
        address = match.group().decode("ascii", "ignore").lower()
        if not address.endswith(SAFE_EMAIL_SUFFIXES):
            issues.append(f"{relative}: non-example email address")
            break
    if any(pattern.search(data) for pattern in SECRETS):
        issues.append(f"{relative}: secret-shaped value")
    return issues


def _scan_public_file(data: bytes, relative: str) -> list[str]:
    issues = scan_bytes(data, relative)
    if relative.startswith(("licenses/", "release/legal/licenses/", "src-tauri/resources/licenses/")):
        # Third-party license/notice files may carry legitimate public contact addresses.
        issues = [issue for issue in issues if "non-example email address" not in issue]
    return issues


def scan_stream(stream, relative: str) -> list[str]:
    issues: list[str] = []
    tail = b""
    while True:
        chunk = stream.read(1024 * 1024)
        if not chunk:
            break
        issues.extend(scan_bytes(tail + chunk, relative))
        if issues:
            return issues
        tail = (tail + chunk)[-256:]
    return issues


def validate_archive(path: Path, relative: str) -> list[str]:
    issues: list[str] = []
    try:
        with zipfile.ZipFile(path) as archive:
            for item in archive.infolist():
                name = item.filename.replace("\\", "/")
                name_path = PurePosixPath(name)
                mode = item.external_attr >> 16
                if stat.S_ISLNK(mode):
                    issues.append(f"{relative}: archive contains a symlink")
                    continue
                if name_path.is_absolute() or re.match(r"^[A-Za-z]:", name) \
                        or any(part in ("..", "") for part in name_path.parts):
                    issues.append(f"{relative}: archive path traversal")
                    continue
                if name.startswith(".") or "/." in name:
                    if not (relative == "tests/fixtures/comic/synthetic.cbz"
                            and name in EXPECTED_HIDDEN_ARCHIVE_ENTRIES):
                        issues.append(f"{relative}: unexpected hidden archive entry")
                        continue
                # This deliberately synthetic bomb is part of the reader's zip-bomb regression suite.
                # Scan its compressed bytes and exact member names, but do not inflate its declared 51 MiB.
                if relative == EXPECTED_OVERSIZE_FIXTURE and item.file_size > 20 * 1024 * 1024:
                    if name != "OEBPS/huge.xhtml" or item.file_size != 51 * 1024 * 1024:
                        issues.append(f"{relative}: unexpected oversized member")
                    continue
                with archive.open(item) as member:
                    issues.extend(scan_stream(member, f"{relative}:{name}"))
    except (OSError, zipfile.BadZipFile, RuntimeError) as error:
        issues.append(f"{relative}: archive could not be checked ({type(error).__name__})")
    return issues


def verify_hash_manifest(root: Path) -> list[str]:
    manifest = root / "PUBLIC_FILE_MANIFEST.sha256"
    if not manifest.exists():
        return []
    issues: list[str] = []
    expected: dict[str, str] = {}
    for line in manifest.read_text(encoding="utf-8").splitlines():
        digest, sep, relative = line.partition("  ")
        if not sep or not re.fullmatch(r"[0-9a-f]{64}", digest):
            issues.append("PUBLIC_FILE_MANIFEST.sha256: malformed line")
            continue
        expected[relative] = digest
    actual = {
        path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in root.rglob("*")
        if path.is_file() and path != manifest and not path.relative_to(root).as_posix().startswith("src-tauri/resources/")
        and not any(part in GENERATED_DIRS for part in path.relative_to(root).parts)
    }
    if set(expected) != set(actual):
        issues.append("PUBLIC_FILE_MANIFEST.sha256: file set does not match snapshot")
    for relative in set(expected) & set(actual):
        if expected[relative] != actual[relative]:
            issues.append(f"PUBLIC_FILE_MANIFEST.sha256: hash mismatch for {relative}")
    return issues


def scan_tree(root: Path, allow_git_checkout: bool = False, verify_hashes: bool = True) -> list[str]:
    issues: list[str] = []
    root = root.resolve(strict=True)
    if not root.is_dir():
        return ["candidate path is not a directory"]
    for current, dirnames, filenames in os.walk(root, followlinks=False):
        current_path = Path(current)
        relative_dir = current_path.relative_to(root).as_posix()
        dirnames[:] = sorted(dirnames)
        for name in list(dirnames):
            path = current_path / name
            relative = (Path(relative_dir) / name).as_posix() if relative_dir != "." else name
            if path.is_symlink():
                issues.append(f"{relative}: symlink is not allowed")
                dirnames.remove(name)
                continue
            if name == ".git":
                if relative == ".git" and allow_git_checkout:
                    dirnames.remove(name)
                    continue
                issues.append(".git: private Git history is not allowed")
                dirnames.remove(name)
                continue
            if name in GENERATED_DIRS:
                dirnames.remove(name)
                continue
            if relative in {".github", ".github/workflows", ".github/ISSUE_TEMPLATE"}:
                continue
            path_issue = validate_relative_path(relative + "/placeholder")
            if path_issue and path_issue != "unapproved hidden path":
                issues.append(f"{relative}: {path_issue}")
            elif path_issue == "unapproved hidden path" and name not in HIDDEN_DIR_ALLOWLIST:
                issues.append(f"{relative}: unapproved hidden directory")
        for name in sorted(filenames):
            path = current_path / name
            relative = (Path(relative_dir) / name).as_posix() if relative_dir != "." else name
            if path.is_symlink():
                issues.append(f"{relative}: symlink is not allowed")
                continue
            path_issue = validate_relative_path(relative)
            if path_issue:
                issues.append(f"{relative}: {path_issue}")
                continue
            resolved = path.resolve(strict=True)
            if not resolved.is_relative_to(root):
                issues.append(f"{relative}: path escapes candidate root")
                continue
            if path.name == "PUBLIC_FILE_MANIFEST.sha256":
                continue
            try:
                issues.extend(_scan_public_file(path.read_bytes(), relative))
                if zipfile.is_zipfile(path):
                    issues.extend(validate_archive(path, relative))
            except OSError:
                issues.append(f"{relative}: file could not be read")
    if verify_hashes:
        issues.extend(verify_hash_manifest(root))
    return sorted(set(issues))


def main() -> int:
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate_directory", type=Path)
    parser.add_argument("--git-checkout", action="store_true", help="ignore only the GitHub Actions checkout .git directory")
    parser.add_argument("--skip-hashes", action="store_true", help="scan a live worktree without enforcing snapshot hashes")
    args = parser.parse_args()
    root = args.candidate_directory.expanduser()
    if root.is_symlink():
        print("Security scan failed: candidate directory cannot be a symlink", file=sys.stderr)
        return 1
    try:
        issues = scan_tree(root, allow_git_checkout=args.git_checkout, verify_hashes=not args.skip_hashes)
    except (OSError, RuntimeError) as error:
        print(f"Security scan failed: {type(error).__name__}", file=sys.stderr)
        return 1
    if issues:
        print("Security scan failed:", file=sys.stderr)
        for issue in issues:
            print(f"- {issue}", file=sys.stderr)
        return 1
    count = sum(1 for p in root.rglob("*") if p.is_file() and not p.is_symlink()
                and not any(part in GENERATED_DIRS for part in p.relative_to(root).parts))
    print(f"Security scan passed: {count} source files; no disallowed private paths, addresses, secrets, or unsafe links")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
