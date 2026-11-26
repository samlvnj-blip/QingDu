# Contributing

Thanks for helping improve QingDu. Please use Issues and Pull Requests in this public repository for ordinary support and contributions. Before opening a pull request:

1. Open or reference an issue for behavior changes.
2. Keep changes focused and use synthetic test data only. Never include private book lists, real server addresses, credentials, or unredacted logs.
3. Run `cargo test -p qingdu-core`, `cargo test -p qingdu-reader`, `node --test "tests/*.test.mjs"`, and the Playwright UI suite described in `docs/public/DEVELOPMENT.md`.
4. Explain behavior changes, tests, platform limitations, and license or asset provenance. Do not contribute images, fonts, or other assets without documenting redistribution permission.
5. Do not add dependencies without explaining their purpose and license.

Pull requests are reviewed before merge. No contribution is automatically accepted. By submitting a contribution, you agree that your original contribution is offered under the same MIT license as QingDu-authored source; third-party material must retain its own license and notices.
