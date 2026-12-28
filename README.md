# Suisei

<p align="center">
  <img src="src-tauri/icons/icon.png" width="120" alt="Suisei 双彗图标">
</p>

<p align="center">
  <a href="https://github.com/Miafetta/suisei/releases"><img src="https://img.shields.io/badge/Version-0.2.0-2762a8" alt="源码版本 0.2.0"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/Windows-x64-0078D4?logo=windows" alt="Windows x64">
  <img src="https://img.shields.io/badge/macOS-ARM64-222222?logo=apple" alt="macOS ARM64">
  <img src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Vue-3-42B883?logo=vuedotjs" alt="Vue 3">
</p>

<p align="center">
  <a href="docs/README.md">English</a> | 简体中文
</p>

**Suisei** 是一款用于迁移本地 Codex 会话的桌面应用。在 CC Switch 中切换账号或 API 服务商后，Suisei 会按你确认的规则更新会话归属，让你在原项目中继续之前的对话。

> Suisei 是独立的第三方项目，与 OpenAI、Codex 和 CC Switch 团队无隶属关系，未经其官方认证。

## 功能

- **会话迁移**覆盖本机所有项目。未归档会话统一跟随当前账号，不支持逐条选择。
- **账号与 API 服务商**自动列出 CC Switch 中的 Codex 账号和服务商。你可以直接选择主账号，查看当前使用的配置和信任状态。
- **已归档会话**默认保留在主账号下，也可以随未归档会话一起迁移。
- **迁移预览**显示目标账号、工作区、API 地址和受影响的会话数量。
- **分开授权**让你独立信任 API 服务商，另行确认会话归属和跨账号迁移方向。自动同步只处理已授权的范围。
- **自定义排序**支持在「设置」的「已信任的同步目标」中拖动排序。重启后保留顺序。
- **本地备份**在更新会话前自动创建。你可以查看同步记录、管理备份，并在操作中断后检查恢复选项。

## 迁移示例

假设你正在调试一个项目，主账号 A 的额度已经用尽。你可以在 CC Switch 中切换到账号 B，在 Suisei 中确认迁移，然后回到 Codex 打开原会话，继续调试。

| 确认迁移范围 | 迁移后的会话归属 |
| --- | --- |
| [![迁移前确认 12 个未归档会话将跟随账号 B](docs/assets/preview-zh.png)](docs/assets/preview-zh.png) | [![迁移后未归档会话归账号 B，已归档会话留在主账号 A](docs/assets/overview-zh.png)](docs/assets/overview-zh.png) |

示例使用模拟数据。12 个未归档会话迁移到账号 B，已归档会话仍保留在主账号 A 下。

## 安装

请从 [GitHub Releases](https://github.com/Miafetta/suisei/releases) 下载适合你系统的安装包及同一版本的 `SHA256SUMS`。如果页面尚无正式版，可参考[源码构建指南](docs/BUILDING.md)。

- **Windows x64** 版使用 NSIS 安装程序，需要 WebView2 运行时。
- **macOS ARM64** 版提供 DMG 磁盘映像，适用于运行 macOS 14 或更高版本的 Apple Silicon Mac。

默认情况下，Windows 安装包和应用未签名，macOS 应用使用临时签名，DMG 未签名，未经 Apple 公证。系统可能阻止安装或启动。请先核对发布说明，按[安装与校验指南](docs/USAGE.md)验证文件摘要和构建来源。从 Codex Provider Sync 升级时，请保留原有数据并按[升级指南](docs/MIGRATION.md)操作。

## 快速开始

### 首次绑定

> Suisei 在 macOS 上默认以只读模式启动。首次绑定前，请在「同步概览」中选择「允许修改数据…」。

1. 单独备份本机会话，停用其他会话同步工具，并在 CC Switch 中关闭「统一 Codex 会话历史」。
2. 在 CC Switch 中添加 Codex 账号，选择你要使用的直连配置。
3. 在 Suisei 的「同步概览」中点击「选择主账号」，核对账号和工作区后点击「设为主账号」。这一步只保存主账号，当前登录不变，自动同步保持暂停。
4. 使用第三方 API 时，先核对服务商和直连地址，点击「信任服务商」。再点击「查看同步目标」，确认会话归属、归档规则和影响范围。

要更换主账号，请打开「设置」中的「账号与 API 服务商」。只有身份可核对的 Codex 账号可设为主账号。更换后请回到概览核对同步目标。

### 日常切换

1. 在 CC Switch 中切换账号或 API 服务商。Suisei 仅支持可核验的直连配置，不支持代理接管、聚合路由或故障转移。
2. 在 Suisei 中核对会话归属和工作区。首次跨账号迁移时，如果提示「仅授权归属」，先保存归属，再打开「查看同步目标」。核对迁移方向和会话数，勾选同意后确认同步。
3. 当 Suisei 显示「会话已同步」时，回到 Codex 打开原项目中的会话。若仍显示旧内容，请重新打开该会话。按默认归档规则，需切回主账号查看归档。

仅使用 API 密钥时，会话归属默认沿用最近核验的 OpenAI 账号。没有核验记录时使用主账号。切换账号后，同一 API 服务商仍可显示「已信任」，新归属需单独授权。更换密钥或直连地址后，请重新核对。详见[使用指南](docs/USAGE.md)。

## 隐私

Suisei 在本机处理会话和备份，不上传对话，也不跨设备同步。**本机其他账号可能看到迁移后的会话。**

使用第三方 API 继续对话时，Codex 可能将已加载的消息发送给该服务商。暂停自动同步无法阻止这一行为。请确认你有权共享这些内容，并妥善保管本地备份。详见[隐私说明](docs/PRIVACY.md)。

## 开发文档

- [从源码构建](docs/BUILDING.md)
- [运行测试](docs/TESTING.md)
- [构建与发布流程](docs/RELEASES.md)
- [更新记录](CHANGELOG.md)

## 参与贡献

提交问题或拉取请求前，请阅读[贡献指南](CONTRIBUTING.md)。公开反馈请使用模拟数据，勿附真实会话、凭据或备份。安全问题请按[安全政策](SECURITY.md)私下报告。

## 许可证

[MIT License](LICENSE) © 2026 Miafetta，包含 Suisei 双彗图标。

供应商列表中的 OpenAI 图形来自 Simple Icons 14.15.0，仅用于识别服务。OpenAI 名称与标识归 OpenAI 所有，图形来源许可不授予商标权。依赖、图形来源及商标使用风险见[第三方声明](docs/THIRD_PARTY_NOTICES.md)。
