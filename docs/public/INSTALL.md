# 安装轻读 / Installing QingDu

## macOS（Apple Silicon）

目前尚无经验证的 macOS 安装包下载。源码已公开；如需提前使用，请按 [`DEVELOPMENT.md`](DEVELOPMENT.md) 自行构建。后续提供 DMG 时，应核对发布页提供的 SHA-256。首发安装包未使用 Apple Developer ID 签名或公证，macOS 可能显示无法验证开发者或阻止打开；不要关闭 Gatekeeper 或运行来源不明的命令。

## Windows（x64）

目前尚无经验证的 Windows 安装包下载。源码已公开；如需提前使用，请按 [`DEVELOPMENT.md`](DEVELOPMENT.md) 在 Windows x64 环境自行构建。后续提供 EXE 时，应核对发布页提供的 SHA-256。未签名构建可能触发 SmartScreen 提示。

## 首次配置

首次启动停留在本地首页，不自动连接服务器。需要使用书库时，在轻读“书库”设置中自行填写 TaleBook 或 Komga 服务地址并测试连接；凭据由操作系统凭据存储管理。只填写自己有权访问的服务，不要在 issue 中发布地址、账号或密钥。

## 已知限制

PDF 不支持；EPUB 只显示文字；Komga 阅读进度保存在本机，不同步到服务器。未签名/未公证安装包可能显示系统安全提示。

## 退出、卸载与阅读数据

应用设置、历史和阅读进度保存在当前用户的应用数据目录。卸载应用不会自动清除这些数据。重新安装后可能继续使用原数据；若需彻底删除，请先在应用内处理历史/缓存，再按系统说明手动移除 QingDu 的用户数据目录。不要直接删除整个共享应用支持目录。

## Windows installation / uninstall

Run the NSIS installer and choose the current-user installation. To remove the app, use Windows Settings → Apps → Installed apps. The installer does not delete QingDu's per-user reading history or cache; remove those only after exporting anything you want to keep and confirming the exact QingDu data folder.
