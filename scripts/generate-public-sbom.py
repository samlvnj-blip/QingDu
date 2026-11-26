#!/usr/bin/env python3
"""Generate target-specific SPDX 2.3 JSON and collect upstream license texts."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib
from urllib.parse import quote

LEGAL_NAME = re.compile(r"(?i)(license|licence|copying|notice|copyright)")
SPDX_EXPR = re.compile(r"^[A-Za-z0-9.+() -]+$")
SPDX_TEXT_SHA256 = {
    "Apache-2.0.txt": "074e6e32c86a4c0ef8b3ed25b721ca23aca83df277cd88106ef7177c354615ff",
    "BSD-3-Clause.txt": "5a93d5831e1297ab10fe643e1a631e83be392896da14ee2951285a79012df69d",
    "MIT.txt": "b05785f9f18e6716bab63424b11454513b9943a222595b70411009202fc592b5",
    "MPL-2.0.txt": "66a3107d5ad6a058aab753eaac2047ccb2ed0e39465dd0fe5844da3e300d5172",
    "Zlib.txt": "bfb1112d49db5b1daecdfef24bd7e2f3ea0bafb33aa67aa0ab51e2bf8407c03d",
}
UNRAR_LICENSE_SHA256 = "6ecc1687808b7d66b24f874755abfed7464d9751ed0001cd4e8e5d9bf397ff8a"


def cargo_metadata(root: Path, platform: str) -> dict:
    command = ["cargo", "metadata", "--locked", "--format-version", "1"]
    if platform != "all":
        command.extend(["--filter-platform", platform])
    try:
        result = subprocess.run(command, cwd=root, check=True, capture_output=True, text=True, encoding="utf-8")
    except subprocess.CalledProcessError as error:
        detail = (error.stderr or error.stdout or "").strip()
        raise SystemExit(f"cargo metadata failed ({error.returncode}): {detail[-4000:]}") from error
    return json.loads(result.stdout)


def package_id(kind: str, name: str, version: str, source_id: str = "") -> str:
    suffix = hashlib.sha256(f"{kind}:{name}:{version}:{source_id}".encode()).hexdigest()[:16]
    return f"SPDXRef-{kind}-{suffix}"


def safe_name(value: str) -> str:
    return re.sub(r"[^A-Za-z0-9._+-]+", "_", value)


def license_expression(raw: object) -> tuple[str, str | None]:
    if isinstance(raw, dict):
        raw = raw.get("type")
    value = raw.strip().replace("|", " OR ") if isinstance(raw, str) else ""
    if value and SPDX_EXPR.fullmatch(value) and any(char.isalnum() for char in value):
        return value, None
    return "NOASSERTION", value or "No declared license metadata"


def copy_legal_files(source_root: Path, destination: Path) -> list[str]:
    copied: list[str] = []
    if not source_root.is_dir():
        return copied
    for path in sorted(source_root.iterdir(), key=lambda item: item.name.casefold()):
        if path.name.startswith(".") or not path.is_file() or path.is_symlink() or not LEGAL_NAME.search(path.name):
            continue
        target = destination / path.name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
        copied.append(target.name)
    return copied


def checksum_for(checksum: str | None) -> list[dict[str, str]]:
    if checksum and re.fullmatch(r"[0-9a-fA-F]{128}", checksum):
        return [{"algorithm": "SHA512", "checksumValue": checksum.lower()}]
    if checksum and re.fullmatch(r"[0-9a-fA-F]{64}", checksum):
        return [{"algorithm": "SHA256", "checksumValue": checksum.lower()}]
    return []


def cargo_lock_checksums(root: Path) -> dict[tuple[str, str, str], str]:
    lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
    return {
        (p["name"], p["version"], p.get("source", "")): p["checksum"]
        for p in lock.get("package", []) if p.get("checksum")
    }


def load_attribution_audit(root: Path) -> dict:
    path = root / "licenses" / "dependency-attribution-audit.json"
    try:
        audit = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise SystemExit(f"Reviewed dependency attribution audit is missing or invalid: {error}") from error
    if audit.get("schema") != 1:
        raise SystemExit("Unsupported dependency attribution audit schema")
    return audit


def cargo_audit_match(root: Path, package: dict, checksum: str | None, audit: dict) -> dict | None:
    record = next((item for item in audit.get("cargo", [])
                   if item.get("name") == package["name"] and item.get("version") == package["version"]), None)
    if not record or not checksum or record.get("checksum") != checksum:
        return None
    vcs_path = Path(package["manifest_path"]).parent / ".cargo_vcs_info.json"
    try:
        vcs = json.loads(vcs_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    git = vcs.get("git", {})
    if git.get("sha1") != record.get("commit"):
        return None
    if vcs.get("path_in_vcs", "") != record.get("path", ""):
        return None
    evidence_paths = [item.strip() for item in str(record.get("license_evidence", "")).split(";")]
    expected_hashes = [item.strip() for item in str(record.get("evidence_sha256", "")).split(";")]
    if len(evidence_paths) != len(expected_hashes):
        return None
    for evidence, expected_hash in zip(evidence_paths, expected_hashes):
        if not evidence:
            return None
        evidence_path = root / evidence
        if not evidence_path.is_file() or evidence_path.is_symlink():
            return None
        if hashlib.sha256(evidence_path.read_bytes()).hexdigest() != expected_hash:
            return None
    return record


def npm_audit_match(root: Path, name: str, version: str, integrity: str, value: dict, audit: dict) -> dict | None:
    record = next((item for item in audit.get("npm", [])
                   if item.get("name") == name and item.get("version") == version), None)
    if not record or not integrity or record.get("integrity") != integrity:
        return None
    if value.get("repository", {}).get("url", "").replace("git+", "").removesuffix(".git") not in (
            record.get("repository"), "https://github.com/tauri-apps/tauri"):
        return None
    evidence_paths = [item.strip() for item in str(record.get("license_evidence", "")).split(";")]
    expected_hashes = [item.strip() for item in str(record.get("evidence_sha256", "")).split(";")]
    if len(evidence_paths) != len(expected_hashes):
        return None
    for evidence, expected_hash in zip(evidence_paths, expected_hashes):
        path = root / evidence
        if not path.is_file() or path.is_symlink():
            return None
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected_hash:
            return None
    return record


def npm_entry_matches_target(entry: dict, platform: str) -> bool:
    target_os, target_cpu = {
        "aarch64-apple-darwin": ("darwin", "arm64"),
        "x86_64-pc-windows-msvc": ("win32", "x64"),
    }.get(platform, (None, None))
    return not (
        (target_os and entry.get("os") and target_os not in entry["os"])
        or (target_cpu and entry.get("cpu") and target_cpu not in entry["cpu"])
    )


def render_attribution_report(root: Path, audit: dict, output: Path, matched: set[tuple[str, str, str]]) -> None:
    rows = [
        "# Audited upstream dependency attribution",
        "",
        "Each entry below is tied to the package-manager lock checksum/integrity and upstream source revision. "
        "A missing package-root NOTICE is recorded as absent only after checking the exact source tree; "
        "it is not replaced with an invented notice.",
        "",
        "| Ecosystem | Package | Locked artifact SHA-256 / integrity | Upstream source | License evidence and SHA-256 | Result |",
        "|---|---|---|---|---|---|",
    ]
    for ecosystem in ("cargo", "npm"):
        for item in audit.get(ecosystem, []):
            key = (ecosystem, item["name"], item["version"])
            state = "matched" if key in matched else "not present in this target inventory"
            evidence = item.get("license_evidence", "").split(";")
            hashes = item.get("evidence_sha256", "").split(";")
            evidence = ", ".join(
                f"{path.strip()} (SHA-256 {digest.strip()})"
                for path, digest in zip(evidence, hashes)
            )
            digest = item.get("checksum") or item.get("integrity", "")
            source_ref = item.get("commit") or item.get("source") or ""
            repo = item.get("repository", "")
            source_url = f"{repo}/tree/{source_ref}/{item.get('path')}" if item.get("path") and item.get("commit") else (f"{repo}/tree/{source_ref}" if source_ref else repo)
            source = f'[{repo} @ {source_ref}]({source_url})'
            rows.append(f'| {ecosystem} | `{item["name"]}@{item["version"]}` | `{digest}` | {source} | `{evidence}` | {state} |')
            rows.append("")
            rows.append(f'  Source path: `{item.get("path", "platform package")}`. {item.get("resolution", "")}')
    (output / "DEPENDENCY-ATTRIBUTION-AUDIT.md").write_text("\n".join(rows) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--platform", default="all", choices=("all", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"))
    parser.add_argument("--output-dir", type=Path, default=Path("release/legal"))
    args = parser.parse_args()
    root = args.root.resolve(strict=True)
    output = args.output_dir if args.output_dir.is_absolute() else root / args.output_dir
    output.mkdir(parents=True, exist_ok=True)
    dependency_texts = output / "licenses" / "dependencies"
    dependency_texts.mkdir(parents=True, exist_ok=True)
    bundled_spdx = root / "licenses" / "spdx"
    spdx_output = output / "licenses" / "spdx"
    if bundled_spdx.is_dir():
        for text_file in sorted(bundled_spdx.glob("*.txt")):
            if text_file.is_symlink() or not text_file.is_file():
                raise SystemExit(f"Unsafe SPDX license text input: {text_file.name}")
            spdx_output.mkdir(parents=True, exist_ok=True)
            expected = SPDX_TEXT_SHA256.get(text_file.name)
            if not expected or hashlib.sha256(text_file.read_bytes()).hexdigest() != expected:
                raise SystemExit(f"SPDX license text changed without review: {text_file.name}")
            shutil.copyfile(text_file, spdx_output / text_file.name)
    available_spdx_texts = {path.stem for path in spdx_output.glob("*.txt")}

    metadata = cargo_metadata(root, args.platform)
    attribution_audit = load_attribution_audit(root)
    matched_attribution: set[tuple[str, str, str]] = set()
    workspace_ids = set(metadata.get("workspace_members", []))
    lock_checksums = cargo_lock_checksums(root)
    packages: list[dict] = []
    package_ids: dict[str, str] = {}
    unresolved: list[str] = []
    relationships: list[dict[str, str]] = []
    cargo_packages: dict[str, dict] = {}

    for package in metadata.get("packages", []):
        if package["id"] in workspace_ids:
            cargo_packages[package["id"]] = package
            package_ids[package["id"]] = package_id("Cargo", package["name"], package["version"], package["id"])
            continue
        name, version = package["name"], package["version"]
        spdx_id = package_id("Cargo", name, version, package["id"])
        package_ids[package["id"]] = spdx_id
        cargo_packages[package["id"]] = package
        expression, comment = license_expression(package.get("license"))
        manifest = Path(package["manifest_path"]).resolve(strict=True)
        package_root = manifest.parent
        legal_path = dependency_texts / "cargo" / f"{safe_name(name)}-{safe_name(version)}"
        copied = copy_legal_files(package_root, legal_path)
        license_file = package.get("license_file")
        if license_file:
            path = Path(license_file)
            if path.is_file() and not path.is_symlink():
                legal_path.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, legal_path / path.name)
                copied.append(path.name)
        checksum = lock_checksums.get((name, version, package.get("source") or ""))
        attribution = cargo_audit_match(root, package, checksum, attribution_audit) if not copied else None
        if attribution:
            for relative in attribution["license_evidence"].split(";"):
                source_path = root / relative.strip()
                legal_path.mkdir(parents=True, exist_ok=True)
                target_path = legal_path / source_path.name
                shutil.copyfile(source_path, target_path)
                copied.append(target_path.name)
            missing_ids = sorted({
                token for token in re.findall(r"[A-Za-z0-9][A-Za-z0-9.+-]*", package.get("license") or "")
                if token not in {"AND", "OR", "WITH"}
            } - available_spdx_texts)
            if missing_ids:
                raise SystemExit(f"Audited package {name} {version} is missing SPDX text: {', '.join(missing_ids)}")
            matched_attribution.add(("cargo", name, version))
        if not copied and not attribution:
            expression_ids = {token for token in re.findall(r"[A-Za-z0-9][A-Za-z0-9.+-]*", package.get("license") or "")
                              if token not in {"AND", "OR", "WITH"}}
            missing_ids = sorted(expression_ids - available_spdx_texts)
            detail = f"standard license texts missing: {', '.join(missing_ids)}" if missing_ids else "package-specific copyright/notice text missing from source archive"
            unresolved.append(f"Cargo {name} {version}: {package.get('license') or 'UNKNOWN'}; {detail}")
        source = package.get("source") or ""
        item = {
            "SPDXID": spdx_id,
            "name": name,
            "versionInfo": version,
            "downloadLocation": f"https://crates.io/crates/{quote(name)}/{quote(version)}" if source else "NOASSERTION",
            "filesAnalyzed": False,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": expression,
            "copyrightText": "NOASSERTION",
            "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl",
                               "referenceLocator": f"pkg:cargo/{quote(name)}@{quote(version)}"}],
            "checksums": checksum_for(checksum),
            "licenseComments": (comment + "; " if comment else "") +
                ("Collected legal files: " + ", ".join(copied) if copied else "License text unavailable in packaged source"),
        }
        packages.append(item)

    for package in cargo_packages.values():
        if package["id"] not in workspace_ids:
            continue
        expression, comment = license_expression(package.get("license"))
        packages.append({
            "SPDXID": package_ids[package["id"]],
            "name": package["name"],
            "versionInfo": package["version"],
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": expression,
            "copyrightText": "Copyright (c) 2026 滁州安控云科技",
            "licenseComments": (comment + "; " if comment else "") + "Project crate only; third-party packages are represented separately.",
        })
    for node in (metadata.get("resolve") or {}).get("nodes", []):
        source_id = package_ids.get(node["id"])
        if not source_id:
            continue
        for dependency in node.get("deps", []):
            target_id = package_ids.get(dependency.get("pkg"))
            if target_id:
                relationships.append({"spdxElementId": source_id, "relationshipType": "DEPENDS_ON",
                                      "relatedSpdxElement": target_id})

    # NPM inventory uses the installed, lockfile-pinned package tree so optional
    # platform packages are recorded separately by each runner.
    node_modules = root / "node_modules"
    if not node_modules.is_dir():
        raise SystemExit("node_modules is missing; run npm ci before creating the SBOM")
    npm_root = json.loads((root / "package-lock.json").read_text(encoding="utf-8"))
    integrity_by_name_version: dict[tuple[str, str], str] = {}
    for key, entry in npm_root.get("packages", {}).items():
        if key.startswith("node_modules/") and isinstance(entry, dict) and entry.get("version"):
            locked_name = key.removeprefix("node_modules/")
            integrity_by_name_version[(locked_name, entry["version"])] = entry.get("integrity", "")
    npm_package_records: list[tuple[Path | None, dict, str, str]] = []
    for location, entry in sorted(npm_root.get("packages", {}).items()):
        if not location.startswith("node_modules/") or not isinstance(entry, dict):
            continue
        locked_name = location.removeprefix("node_modules/")
        version = str(entry.get("version", ""))
        if not version:
            continue
        if not npm_entry_matches_target(entry, args.platform):
            continue
        package_root = node_modules / locked_name
        value: dict = {}
        package_json = package_root / "package.json"
        if package_json.is_file() and not package_json.is_symlink():
            try:
                value = json.loads(package_json.read_text(encoding="utf-8"))
            except (OSError, json.JSONDecodeError):
                value = {}
        name = str(value.get("name") or locked_name)
        value.setdefault("name", name)
        value.setdefault("version", version)
        value.setdefault("license", entry.get("license"))
        integrity = str(entry.get("integrity", ""))
        audited = next((item for item in attribution_audit.get("npm", [])
                        if item.get("name") == name and item.get("version") == version
                        and item.get("integrity") == integrity), None)
        if audited:
            value.setdefault("repository", {"url": audited.get("repository", "")})
        spdx_id = package_id("NPM", name, version, location.removeprefix("node_modules/"))
        npm_package_records.append((package_root if package_root.is_dir() else None, value, spdx_id, integrity))

    for package_root, value, spdx_id, integrity in npm_package_records:
        name, version = str(value["name"]), str(value["version"])
        expression, comment = license_expression(value.get("license"))
        legal_path = dependency_texts / "npm" / f"{safe_name(name)}-{safe_name(version)}"
        copied = copy_legal_files(package_root, legal_path) if package_root else []
        attribution = npm_audit_match(root, name, version, integrity, value, attribution_audit) if not copied else None
        if attribution:
            for relative in attribution["license_evidence"].split(";"):
                source_path = root / relative.strip()
                legal_path.mkdir(parents=True, exist_ok=True)
                target_path = legal_path / source_path.name
                shutil.copyfile(source_path, target_path)
                copied.append(target_path.name)
            missing_ids = sorted({
                token for token in re.findall(r"[A-Za-z0-9][A-Za-z0-9.+-]*", str(value.get("license") or ""))
                if token not in {"AND", "OR", "WITH"}
            } - available_spdx_texts)
            if missing_ids:
                raise SystemExit(f"Audited npm package {name} {version} is missing SPDX text: {', '.join(missing_ids)}")
            matched_attribution.add(("npm", name, version))
        if not copied and not attribution:
            expression_ids = {token for token in re.findall(r"[A-Za-z0-9][A-Za-z0-9.+-]*", str(value.get("license") or ""))
                              if token not in {"AND", "OR", "WITH"}}
            missing_ids = sorted(expression_ids - available_spdx_texts)
            detail = f"standard license texts missing: {', '.join(missing_ids)}" if missing_ids else "package-specific copyright/notice text missing from installed package"
            unresolved.append(f"npm {name} {version}: {value.get('license') or 'UNKNOWN'}; {detail}")
        digest = ""
        if integrity.startswith("sha512-"):
            import base64
            import binascii
            try:
                digest = binascii.hexlify(base64.b64decode(integrity[7:])).decode("ascii")
            except (ValueError, binascii.Error):
                digest = ""
        packages.append({
            "SPDXID": spdx_id,
            "name": name,
            "versionInfo": version,
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": expression,
            "copyrightText": "NOASSERTION",
            "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl",
                               "referenceLocator": f"pkg:npm/{quote(name, safe='@/') }@{quote(version)}"}],
            "checksums": checksum_for(digest),
            "licenseComments": (comment + "; " if comment else "") +
                ("Collected legal files: " + ", ".join(copied) if copied else "License text unavailable in installed package"),
        })

    # Explicitly represent the vendored UnRAR source separately from its Rust FFI
    # wrapper's declared MIT/Apache license.
    lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
    unrar = next((p for p in lock.get("package", []) if p["name"] == "unrar_sys"), None)
    if not unrar:
        raise SystemExit("Cargo.lock does not contain unrar_sys")
    cargo_home = Path(os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")))
    license_paths = list((cargo_home / "registry/src").glob(
        f"*/unrar_sys-{unrar['version']}/vendor/unrar/license.txt"))
    if len(license_paths) != 1:
        raise SystemExit(f"Expected one full UnRAR license for locked version {unrar['version']}")
    unrar_text = license_paths[0].read_bytes()
    if unrar["version"] == "0.5.8" and hashlib.sha256(unrar_text).hexdigest() != UNRAR_LICENSE_SHA256:
        raise SystemExit("UnRAR 0.5.8 license text differs from the reviewed lockfile copy")
    (output / "licenses").mkdir(parents=True, exist_ok=True)
    shutil.copyfile(license_paths[0], output / "licenses" / "UNRAR-license.txt")
    unrar_ref = "LicenseRef-RARLAB-UnRAR"
    unrar_id = package_id("UnRAR", "RARLAB-UnRAR-source", unrar["version"])
    packages.append({
        "SPDXID": unrar_id,
        "name": "RARLAB UnRAR source (vendored by unrar_sys)",
        "versionInfo": unrar["version"],
        "downloadLocation": "NOASSERTION",
        "filesAnalyzed": False,
        "licenseConcluded": unrar_ref,
        "licenseDeclared": unrar_ref,
        "copyrightText": "NOASSERTION",
        "licenseComments": "Distinct from the unrar_sys Rust binding license; full text is licenses/UNRAR-license.txt.",
    })
    unrar_binding = next((package for package in cargo_packages.values() if package["name"] == "unrar_sys"), None)
    if unrar_binding and package_ids.get(unrar_binding["id"]):
        relationships.append({"spdxElementId": package_ids[unrar_binding["id"]],
                              "relationshipType": "CONTAINS", "relatedSpdxElement": unrar_id})

    # SPDX expressions can contain a custom reference when the full text is
    # supplied in extractedLicensingInfo.
    product_version = json.loads((root / "package.json").read_text(encoding="utf-8"))["version"]
    source_digest = hashlib.sha256((root / "Cargo.lock").read_bytes() + (root / "package-lock.json").read_bytes()).hexdigest()
    now = datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")
    doc_name = f"QingDu-{product_version}-{args.platform}"
    document = {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": doc_name,
        "documentNamespace": f"https://qingdu-reader.invalid/spdx/{quote(doc_name)}-{source_digest}",
        "creationInfo": {"creators": ["Tool: QingDu generate-public-sbom.py"], "created": now},
        "packages": packages,
        "relationships": ([{"spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES",
                             "relatedSpdxElement": package["SPDXID"]} for package in packages] + relationships),
        "extractedLicensingInfo": [{"licenseId": unrar_ref, "name": "RARLAB UnRAR license",
                                    "extractedText": unrar_text.decode("utf-8", "replace"),
                                    "crossRefs": [{"url": "https://www.rarlab.com/rar_add.htm", "isLive": True,
                                                   "isValid": True, "isWayBackLink": False, "order": 0}]}],
    }
    (output / "SBOM.spdx.json").write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    unrar_sha = hashlib.sha256(unrar_text).hexdigest()
    render_attribution_report(root, attribution_audit, output, matched_attribution)
    unresolved_path = output / "UNRESOLVED-LICENSE-TEXTS.md"
    unresolved_content = "# Unresolved dependency attribution notices\n\n"
    unresolved_content += f"Target: `{args.platform}`.\n\n"
    if unresolved:
        unresolved_content += "The following package archives do not include their package-specific copyright/notice files. Generic SPDX license texts are included where applicable, but these package notices must be reviewed and recovered from authoritative upstream releases before distributing an installer.\n\n"
        unresolved_content += "\n".join(f"- {line}" for line in sorted(unresolved)) + "\n"
    else:
        unresolved_content += "No missing package-specific copyright or notice files were found. This does not replace legal review of package contents or system dependencies.\n"
    unresolved_path.write_text(unresolved_content, encoding="utf-8")
    (output / "PLATFORM-RUNTIME-NOTES.md").write_text(
        f"# Platform runtime dependency notes\n\nTarget: `{args.platform}`.\n\n"
        "The SPDX file covers the target-filtered Cargo graph and installed npm package graph. "
        "It does not treat operating-system-provided frameworks/runtime components as redistributable packages. "
        "Inspect the final app/installer on its native runner and append the `otool` or PE import report here.\n",
        encoding="utf-8",
    )
    print(f"SPDX 2.3 SBOM generated for {args.platform}: {len(packages)} packages")
    print(f"UnRAR {unrar['version']} full license copied; SHA-256 {unrar_sha}")
    print(f"Reviewed upstream attribution records matched: {len(matched_attribution)}")
    print(f"Dependency packages with unresolved license/notice evidence: {len(unresolved)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
