# QingDu Reader

QingDu is a desktop reader for macOS (Apple Silicon) and Windows (x64). It focuses on TXT novels and local comics on large screens, and can connect to a user's own TaleBook and Komga libraries.

QingDu-authored source code is licensed under MIT. Copyright holder: Chuzhou Ankongyun Technology (滁州安控云科技). The distribution also includes third-party components under their own licenses; UnRAR has specific use restrictions. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The combined distribution is not wholly MIT-licensed and is not represented as uniformly OSI-approved.

## Features

- Local TXT reading with common Chinese encodings, a wide reading area, adjustable auto-scroll, Space to pause, font and layout controls, whole-text underline, history, and per-book progress.
- Local comics in ZIP, CBZ, RAR, and CBR formats, with cover and wide-page grouping, two-page spreads, reading direction controls, auto-advance, and saved progress.
- TaleBook browsing and opening supported formats in QingDu. MOBI/AZW3 use the server-side conversion flow after user confirmation.
- Komga library, series, and book browsing with the QingDu comic reader. Reading progress is stored locally.
- Next-chapter playback for local and Komga comics, with manual navigation and controls to disable or cancel auto-advance.
- Credentials are stored using the operating system credential store. Library server addresses are editable in the app.

## Limitations and release status

- PDF is unsupported; EPUB currently displays text only.
- Komga progress is not synchronized to the server.
- Installers are not code-signed or notarized. Gatekeeper or SmartScreen warnings may appear on first launch.
- The metadata knowledge-library feature is not included in this release.

## Downloads

The source code is now publicly available in this repository. macOS and Windows installers are still undergoing cross-platform build and validation; no verified installer download is available yet. You can build QingDu locally by following the development guide below. CI test artifacts are not production installers.

## Library setup

The first run does not prefill or connect to any library. Enter your own TaleBook or Komga URL in the library settings and test the connection. Never commit real server addresses, accounts, or credentials.

## Development

Requirements: Node.js 20+, stable Rust, and Xcode Command Line Tools for macOS builds.

```sh
npm ci
cargo test -p qingdu-core
cargo test -p qingdu-reader
node --test "tests/*.test.mjs"
CHROME_BIN="/path/to/Chrome" python3 tests/ui/run_ui_tests.py
npm run tauri dev
```

Playwright and Chrome are separate development-test prerequisites, not application runtime dependencies. Set `CHROME_BIN` to your installed Chrome binary. Do not connect untrusted environments to private libraries or import private collections.

## Roadmap

- **Stable functionality:** local TXT and comic reading, TaleBook and Komga library access.
- **Future direction:** improve signing and notarization, strengthen platform verification, and evaluate metadata-library enhancements.
- Roadmap items are not implemented features or delivery-date commitments.

## Installation and assets

See [`docs/public/INSTALL.md`](docs/public/INSTALL.md) for current installation status and first-run guidance, and [`docs/public/DEVELOPMENT.md`](docs/public/DEVELOPMENT.md) for build and test commands. The approved product icon's source and generation process are documented in [`ASSET_PROVENANCE.md`](ASSET_PROVENANCE.md).

## Contributing and support

Use the public repository's Issues to report problems and Pull Requests to propose changes. Read the contribution guide, security policy, and code of conduct first. Do not post accounts, tokens, private book lists, or unredacted logs in public issues.

## License

QingDu-authored source code is licensed under the MIT License in [`LICENSE`](LICENSE). Third-party components retain their own licenses. UnRAR is separately licensed and allows RAR handling and extraction while restricting development of a RAR-compatible archiver. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and the full license text included with the source and build artifacts.
