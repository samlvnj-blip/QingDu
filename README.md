# 轻读 QingDu Reader

轻读是一款面向 macOS（Apple Silicon）和 Windows（x64）的桌面阅读器，适合在大屏上阅读 TXT 小说和本地漫画，并连接用户自己管理的 TaleBook 与 Komga 书库。

轻读自有源码采用 MIT 许可证，版权所有者为滁州安控云科技。发行物还包含采用各自独立许可的第三方组件；UnRAR 有特定用途限制，详见 [第三方声明](THIRD_PARTY_NOTICES.md)。不能据此认为发行物的全部组件均采用 MIT 或均符合 OSI 开源定义。

## 功能

- 本地 TXT 阅读：常见中文编码、宽屏正文、自动滚动与调速、空格暂停、字号与排版设置、全文下划线、历史和每本书独立进度。
- 本地漫画：ZIP、CBZ、RAR、CBR；封面和宽页单独成组、双页阅读、左右阅读方向、自动翻组和阅读进度。
- TaleBook：浏览书目并在轻读中打开支持的格式；MOBI/AZW3 使用服务端转换流程并由用户确认。
- Komga：浏览书库、系列和册，在轻读漫画阅读器中阅读；阅读进度保存在本机。
- 自动下一话：本地漫画按目录和命名顺序、Komga 漫画按系列册号续读；支持关闭、手动切换和空格取消。
- 用户凭据存入操作系统凭据存储。书库地址可在应用设置中编辑。

## 已知限制与安装提示

- PDF 不支持；EPUB 目前只显示文字。
- Komga 阅读进度仅保存在本机，不同步到 Komga 服务器。
- 安装包尚未代码签名或公证。首次运行可能出现 macOS Gatekeeper 或 Windows SmartScreen 提示。
- 知识图书馆仍在未合并的研发分支中，不属于当前稳定版本功能。

## 获取应用

轻读源码现已在本公开仓库发布。macOS 与 Windows 安装包仍在跨平台构建和验收中，目前没有经验证的安装包下载链接。需要使用轻读时，可按下方开发指南在自己的电脑上构建；请勿把 CI 测试产物当作正式安装包。

## 连接书库

首次运行不会预填或连接任何书库。使用前，在书库设置中填写自己的 TaleBook 或 Komga 地址并测试连接。不要把真实服务器地址、账号或密钥提交到源码。

## 本地开发

需要 Node.js 20+、Rust stable 和 macOS Xcode Command Line Tools（macOS 构建时）。

```sh
npm ci
cargo test -p qingdu-core
cargo test -p qingdu-reader
node --test "tests/*.test.mjs"
CHROME_BIN="/path/to/Chrome" python3 tests/ui/run_ui_tests.py
npm run tauri dev
```

Playwright 与 Chrome 需由开发环境单独准备；它们不是应用运行依赖。UI 测试命令应使用本机 Chrome 的实际路径。不要在不受信任环境中打开真实书库或导入私人资料。

## 路线图

- **当前稳定功能：** 本地 TXT 与漫画阅读、TaleBook/Komga 书库接入。
- **后续方向：** 改善安装签名与公证、持续提升跨平台验收、评估元数据检索等增强功能。
- 规划内容不代表已经实现或承诺的发布日期。

## 安装与素材

安装步骤、首次运行安全提示、开发和测试方法见 [`docs/public/INSTALL.md`](docs/public/INSTALL.md) 与 [`docs/public/DEVELOPMENT.md`](docs/public/DEVELOPMENT.md)。应用图标的生成来源和资源记录见 [`ASSET_PROVENANCE.md`](ASSET_PROVENANCE.md)。

## 参与和反馈

公开仓库启用后，请通过该仓库的 Issues 报告问题、通过 Pull Request 提交修改。开始前请阅读贡献指南、安全政策和行为准则。不要在公开 Issue 中贴账号、令牌、私人书目或未经脱敏的日志。

## 许可证

轻读自有源码按根目录 [`LICENSE`](LICENSE) 中的 MIT 许可证授权。第三方组件保留各自许可证；UnRAR 采用独立许可，允许免费处理和解压 RAR，但限制开发 RAR 兼容压缩器。请阅读 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) 及所附完整许可文本。

可阅读英文介绍：[README_EN.md](README_EN.md)。
