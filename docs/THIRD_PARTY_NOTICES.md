# 第三方组件与素材

Suisei 自有代码使用 [MIT 许可证](../LICENSE)，版权行采用 2026 Miafetta。第三方代码、素材、产品名称和商标保留各自权利。项目与 OpenAI、Codex、CC Switch 团队没有官方关系。

## 依赖

[依赖清单和许可正文](THIRD_PARTY_LICENSES.txt)覆盖当前锁文件中的 469 个 Cargo 条目（不含项目自身）、117 个 npm 条目，另列 Windows 安装组件。包含可选平台、开发及构建工具，不能据此推断每个组件都被链接进二进制。`metadata` 表示仅用于开发或其他平台且未在本机构建树安装的 npm 条目。Windows 安装目录和 Mac 应用资源中包含项目许可与该清单。

| 组件 | 核对依据 |
| --- | --- |
| Vue、Tauri JS API、Lucide Vue | 随包 LICENSE。Vue 使用 MIT，Tauri API 可选 MIT 或 Apache-2.0。[Lucide](https://github.com/lucide-icons/lucide/blob/main/LICENSE) 保留 ISC 与源自 Feather 的 MIT 声明 |
| Rust 与 Tauri 生态 | 锁定版本的 Cargo 元数据、源码包及上游许可。双授权组件按可选项使用，组合条款分别保留。Zstandard、SQLite 绑定和 Unicode 数据的声明见清单 |
| MPL-2.0 | `cssparser`、`cssparser-macros`、`dtoa-short`、`option-ext` 和 `selectors` 的未修改源码可从清单所列精确版本链接获取。分发时保留源码获取途径及 [MPL 说明](https://www.mozilla.org/en-US/MPL/2.0/FAQ/) |
| WebView2Loader | [Microsoft.Web.WebView2 1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47) 的 x64 文件，保留 SDK 的 LICENSE 和 NOTICE。运行时另受微软条款约束 |
| Windows 安装器 | [NSIS](https://nsis.sourceforge.io/License)、Modern UI、NSISdl 及 nsis_tauri_utils 的随附许可。更新打包工具时需复查具体组件版本 |
| Mac 绑定 | objc2 系列的上游声明包含 Apple SDK 相关说明。发布 DMG 前需在原生工具链上核对实际链接内容和分发条件 |

## 图形和品牌

图标和素材的使用范围见[素材来源与核对流程](ASSETS.md)。项目许可不授予第三方商标权。

- Suisei 的[双彗源图](../src-tauri/icons/duo.svg)、[界面标记](../src/components/BrandMark.vue)及配套 PNG、ICO 和 ICNS 图标由 Miafetta 随本项目按 [MIT 许可证](../LICENSE)分发。
- [ProviderIcon.vue](../src/components/ProviderIcon.vue) 中用于识别 OpenAI 服务的图形路径与 [Simple Icons 14.15.0](https://github.com/simple-icons/simple-icons/blob/14.15.0/icons/openai.svg) 一致。OpenAI 名称和标识属于 OpenAI。参见 [CC0](https://github.com/simple-icons/simple-icons/blob/14.15.0/LICENSE.md)、[免责声明](https://github.com/simple-icons/simple-icons/blob/14.15.0/DISCLAIMER.md)和 [OpenAI 品牌规范](https://openai.com/brand/)。该来源不保证符合当前品牌规范。具体图形版本、颜色和展示方式仍有商标使用风险，不能视作官方授权、认证或合作关系。
- 文档截图由合成数据驱动本项目生成。README 徽章由 Shields.io 提供，仅在查看文档时加载。应用采用系统字体，无需另行下载图片或字体。

更新任一锁文件或平台工具后，核对新增组件的来源、许可证、版权文本和所需源码链接，同步修改清单。`node --test tests/release.test.mjs` 会检查锁定版本的覆盖情况，不能代替对条款和分发权的复核。
