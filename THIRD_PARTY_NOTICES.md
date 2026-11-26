# Third-party notices

QingDu-authored source code is licensed under the MIT License in `LICENSE`. Third-party components retain their own licenses; this application bundle is not wholly MIT-licensed and is not represented as uniformly OSI-approved. The dependency inventory, SPDX SBOM, and collected notices are generated for each target platform during CI and included in the build artifact and app resources.

## Direct Rust dependencies

| Package | Purpose | Declared license |
|---|---|---|
| Tauri, tauri-build, tauri-plugin-dialog | Desktop shell, packaging, native dialogs | MIT OR Apache-2.0 |
| encoding_rs | Text encoding | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| quick-xml | XML parsing | MIT |
| serde, serde_json | Serialization | MIT OR Apache-2.0 |
| sha2 | Hashing | MIT OR Apache-2.0 |
| url | URL parsing | MIT OR Apache-2.0 |
| zip | ZIP/CBZ reading | MIT |
| unrar / unrar_sys | RAR/CBR reading | Rust bindings declare MIT OR Apache-2.0; vendored UnRAR source has a separate RARLAB license |
| reqwest | HTTP client | MIT OR Apache-2.0 |
| keyring | OS credential store | MIT OR Apache-2.0 |

## Direct JavaScript build dependency

| Package | Purpose | Declared license |
|---|---|---|
| `@tauri-apps/cli` | Tauri development and packaging CLI | Apache-2.0 OR MIT |

## Special UnRAR notice

The application includes UnRAR source through the `unrar` crate. The upstream license allows free use for handling and extracting RAR archives, but prohibits using the source to develop a RAR/WinRAR-compatible archiver or to recreate the proprietary RAR compression algorithm. The full license text is distributed as `licenses/UNRAR-license.txt` in this candidate. See the upstream [RARLAB UnRAR source page](https://www.rarlab.com/rar_add.htm) and [license text](https://github.com/pmachapman/unrar/blob/master/license.txt).

The UnRAR terms are independent from the QingDu MIT license and apply to that component. They permit use for handling and extracting RAR archives but prohibit using the source to develop a RAR/WinRAR-compatible archiver or recreate the proprietary RAR compression algorithm. The full license text is distributed at `licenses/UNRAR-license.txt`. Do not describe every component in the combined application as MIT-licensed or as satisfying one uniform open-source definition.

## Transitive dependencies and platform notices

Use the target-specific SPDX 2.3 SBOM, `DEPENDENCY-LICENSES.md`, and `DEPENDENCY-ATTRIBUTION-AUDIT.md` generated from `Cargo.lock`, `package-lock.json`, and installed package metadata. The attribution report ties reviewed packages to exact lock checksums, upstream revisions, source paths, and license-text hashes. The artifact also includes each discovered upstream license/notice file under `licenses/dependencies/`, the reviewed upstream license evidence under `licenses/upstream/`, referenced SPDX license texts, and the complete UnRAR license. Platform notes list the macOS system frameworks or Windows runtime imports used by the actual runner build. The SPDX SBOM records declared package licenses; it does not replace legal review of package contents or native system components. `UNRESOLVED-LICENSE-TEXTS.md` must contain no package rows before an installer is distributed.
