# 构建 Suisei

使用 Node.js 24.2 或更新版本、稳定版 Rust、锁文件和 [Tauri 2 平台依赖](https://v2.tauri.app/start/prerequisites/)。Windows x64 需要 WebView2、PowerShell 7 和可从命令行调用的 7-Zip。常规开发使用 MSVC，也可使用匹配 x64 GNU 工具链的 MinGW 环境。macOS 14+ 仅支持原生 Apple Silicon，安装 Xcode 工具。请用无个人配置和历史数据的独立副本。

```sh
npm ci
npm run build
node --test tests/release.test.mjs
```

| 主机 | 构建命令 | 发布目录中的文件 |
| --- | --- | --- |
| Windows x64 | `node scripts/build-desktop.mjs nsis` | `Suisei-<version>-windows-x64-setup.exe` |
| macOS ARM64 | `node scripts/build-desktop.mjs dmg` | `Suisei-<version>-macos-arm64.dmg` |

每个平台在干净工作区的 `release/` 下生成一个安装文件和一份 `SHA256SUMS`。打包脚本校验版本、原生架构、包内程序、签名状态和路径，调用 Tauri 的 CI 构建并传递 `--locked`。Rust 源码、用户目录、临时目录、工具链、Cargo 和目标路径经 `--remap-path-prefix` 映射到固定前缀。直接调用 `tauri build` 会跳过这些保护。原始安装包在 Cargo 目标目录的 `release/bundle/` 下。只使用校验完成后的交付文件。

`npm run tauri dev` 会启动原生程序并访问当前用户数据，请仅在隔离环境使用。浏览器中的 Vite 预览没有原生写入权限。测试和发版流程见[测试](TESTING.md)、[发布](RELEASES.md)。

普通 CI 与正式构建都分为 `compile` 和 `bundle` 两个阶段。常规本地构建可使用上表的一步命令，无需证书或发布权限。Windows 默认生成未签名的安装包和应用，Mac 默认生成临时签名的应用和未签名的 DMG。正式发布可单独选择 Authenticode 或 Developer ID 和公证。相关配置见[发布流程](RELEASES.md)。
