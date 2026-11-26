#!/usr/bin/env python3
"""Generate a versioned Cargo/npm license inventory using only lockfiles and installs."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys


def cargo_packages(root: Path, platform: str = "all") -> list[dict[str, str]]:
    command = ["cargo", "metadata", "--locked", "--format-version", "1"]
    if platform != "all":
        command.extend(["--filter-platform", platform])
    try:
        result = subprocess.run(
            command,
            cwd=root, check=True, capture_output=True, text=True, encoding="utf-8",
        )
    except subprocess.CalledProcessError as error:
        detail = (error.stderr or error.stdout or "").strip()
        raise SystemExit(f"cargo metadata failed ({error.returncode}): {detail[-4000:]}") from error
    metadata = json.loads(result.stdout)
    packages = []
    workspace = set(metadata.get("workspace_members", []))
    for package in metadata.get("packages", []):
        if package["id"] in workspace:
            continue
        packages.append({
            "name": package["name"],
            "version": package["version"],
            "license": package.get("license") or "UNKNOWN",
        })
    return sorted(packages, key=lambda item: (item["name"].casefold(), item["version"]))


def npm_license(package: dict) -> str:
    value = package.get("license")
    if isinstance(value, str) and value.strip():
        return value.strip().replace("|", " OR ")
    if isinstance(value, dict) and value.get("type"):
        return str(value["type"]).strip()
    values = package.get("licenses")
    if isinstance(values, list):
        names = [str(item.get("type", "")).strip() if isinstance(item, dict) else str(item).strip()
                 for item in values]
        names = [name for name in names if name]
        if names:
            return " OR ".join(names)
    return "UNKNOWN"


def npm_packages(root: Path) -> list[dict[str, str]]:
    modules = root / "node_modules"
    if not modules.is_dir():
        raise SystemExit("node_modules is missing; run npm ci before generating the inventory")
    packages: dict[tuple[str, str], str] = {}
    for package_file in modules.rglob("package.json"):
        if package_file.is_symlink() or ".bin" in package_file.parts:
            continue
        try:
            value = json.loads(package_file.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if not isinstance(value, dict) or not value.get("name") or not value.get("version"):
            continue
        packages[(str(value["name"]), str(value["version"]))] = npm_license(value)
    return [
        {"name": name, "version": version, "license": license_name}
        for (name, version), license_name in sorted(packages.items(), key=lambda item: (item[0][0].casefold(), item[0][1]))
    ]


def render_section(title: str, packages: list[dict[str, str]]) -> tuple[str, int]:
    rows = [f"## {title}", "", "| Package | Version | Declared license |", "|---|---:|---|"]
    unknown = 0
    for package in packages:
        license_name = package["license"].replace("|", "\\|").replace("\n", " ")
        if license_name == "UNKNOWN":
            unknown += 1
        rows.append(f"| `{package['name']}` | `{package['version']}` | {license_name} |")
    return "\n".join(rows), unknown


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd(), help="public snapshot root (default: cwd)")
    parser.add_argument("--platform", default="all", choices=("all", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"),
                        help="target triple for the Rust dependency graph")
    parser.add_argument("--output", type=Path, default=Path("DEPENDENCY-LICENSES.md"))
    args = parser.parse_args()
    root = args.root.resolve(strict=True)
    cargo = cargo_packages(root, args.platform)
    npm = npm_packages(root)
    cargo_text, cargo_unknown = render_section("Rust dependencies (Cargo.lock)", cargo)
    npm_text, npm_unknown = render_section("JavaScript dependencies (package-lock.json / npm ci)", npm)
    package_version = json.loads((root / "package.json").read_text(encoding="utf-8"))["version"]
    content = (
        "# Dependency license inventory\n\n"
        f"Generated for QingDu {package_version} from the locked dependency graph (target: {args.platform}).\n\n"
        "This is a versioned inventory of declared license metadata, not legal advice or a complete SBOM. "
        "Review platform frameworks and vendored sources separately. The bundled UnRAR source remains under "
        "its separate license in `licenses/UNRAR-license.txt`.\n\n"
        f"- Rust package count: {len(cargo)}\n- JavaScript package count: {len(npm)}\n"
        f"- Missing license metadata: {cargo_unknown + npm_unknown}\n\n"
        f"{cargo_text}\n\n{npm_text}\n"
    )
    output = args.output if args.output.is_absolute() else root / args.output
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(content, encoding="utf-8")
    print(f"Generated {output.relative_to(root) if output.is_relative_to(root) else output}")
    print(f"Rust packages: {len(cargo)}; npm packages: {len(npm)}; missing license metadata: {cargo_unknown + npm_unknown}")
    if cargo_unknown + npm_unknown:
        print("License inventory has UNKNOWN entries; publication review must resolve them.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
