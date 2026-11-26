# Development

## Requirements

- Node.js 24.x and npm (version locked by the installed Node.js toolchain).
- Rust 1.99.1, pinned in `rust-toolchain.toml`.
- macOS: Xcode Command Line Tools. Windows: Visual Studio C++ Build Tools and WebView2 prerequisites for Tauri.
- Python 3.13 and Playwright Python requirements from `tests/ui/requirements.txt` for UI tests.

## Build and tests

```sh
npm ci
cargo test -p qingdu-core
cargo test -p qingdu-reader
cargo build -p qingdu-reader
node --test "tests/*.test.mjs"
python -m pip install -r tests/ui/requirements.txt
python -m playwright install chromium
CHROME_BIN="$(python -c 'from playwright.sync_api import sync_playwright; p=sync_playwright().start(); print(p.chromium.executable_path); p.stop()')" python tests/ui/run_ui_tests.py
python tests/test_public_snapshot_tools.py
npm run tauri dev
```

The UI suite uses synthetic data and a browser; it does not verify native keychain behavior. Run `npm run tauri dev` manually in a desktop session for native-window checks. Never use real personal libraries or credentials in tests.

Run `python scripts/check-public-snapshot.py . --git-checkout --skip-hashes` to scan the checked-out public source. The stricter default mode checks an exported candidate without `.git` and validates its generated file hash manifest. The product icon and the reviewed upstream license evidence are included in this source release. Before distributing an installer, generate target-specific legal resources and run `python scripts/check-public-release.py .`; the gate also checks the current target's generated SBOM, attribution report, and unresolved-license report.

## Packaging

Before packaging, generate target-specific dependency inventory, SPDX SBOM, and license resources:

```sh
python scripts/generate-dependency-license-inventory.py --platform aarch64-apple-darwin --output release/legal/DEPENDENCY-LICENSES.md
python scripts/generate-public-sbom.py --platform aarch64-apple-darwin --output-dir release/legal
cp THIRD_PARTY_NOTICES.md release/legal/THIRD_PARTY_NOTICES.md
python scripts/check-public-release.py .
mkdir -p src-tauri/resources
cp -R release/legal/. src-tauri/resources/
```

For Windows x64, use `--platform x86_64-pc-windows-msvc` in the inventory and SBOM commands above, then copy `release/legal/.` into `src-tauri/resources/` (PowerShell: `Copy-Item -Recurse -Force release/legal/* src-tauri/resources/`). Run the release gate after generating the legal files in `release/legal` and before copying them into `src-tauri/resources/`. Then `npm run tauri build -- --bundles dmg` creates a macOS DMG on Apple Silicon, and `npm run tauri build -- --bundles nsis` creates a Windows installer on Windows x64. CI artifacts are unsigned and expire after 14 days. The workflow does not create GitHub Releases. Code signing and notarization are not configured. A successful source gate or CI artifact is not by itself approval to distribute an installer.
