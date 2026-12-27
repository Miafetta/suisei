# 素材来源与核对流程

## 来源与适用范围

| 范围 | 来源 | 分发说明 |
| --- | --- | --- |
| [双彗源图](../src-tauri/icons/duo.svg)、[界面标记](../src/components/BrandMark.vue)、PNG、ICO、ICNS | 沿用更名前的项目图形。SVG 的 SHA-256 为 `93671542eb1a4c1ca271cd749e31cff2bebcb3a5b1770ce711ea2dcd991df10d`（LF） | 已确认由 Miafetta 随项目按 [MIT 许可证](../LICENSE)公开和分发，包含源码、应用及安装包 |
| [供应商图形](../src/components/ProviderIcon.vue) | 仅作服务识别。上游路径、版本、许可与免责声明见[第三方声明](THIRD_PARTY_NOTICES.md) | 对照 [OpenAI 品牌规范](https://openai.com/brand/) 核对具体版本、使用范围和必要授权。现行指南要求避免使用旧版 Blossom，不能仅凭源文件的 CC0 声明判定商标使用合规 |

Suisei 与 OpenAI 没有官方关系。OpenAI 名称与标识属于 OpenAI，应用内仅用于识别服务。引用第三方来源仍有商标使用风险，项目的 MIT 许可证没有改变第三方权利。请勿把合同、身份或账号信息放入公开仓库。

## 文档截图

两种语言的截图使用相同的模拟账号、会话和备份。按[测试指南](TESTING.md)重新生成截图后，请核对以下内容。

| 页面 | 简体中文 | English | 核对要点 |
| --- | --- | --- | --- |
| 迁移确认 | [查看中文截图](assets/preview-zh.png) | [View in English](assets/preview-en.png) | 从主账号 A 切换到 B，待迁移 12 个未归档会话 |
| 迁移结果 | [查看中文截图](assets/overview-zh.png) | [View in English](assets/overview-en.png) | 未归档会话跟随 B，已归档会话留在 A |
| 备份管理 | [查看中文截图](assets/backups-zh.png) | [View in English](assets/backups-en.png) | 使用固定日期和模拟备份，无真实会话 |

## 将核对结果用于发布

在已评审的源码上运行 `node scripts/release.mjs assets`。它按相对路径排序，汇总图标目录、文档图片、双彗标记、状态插图、供应商图形组件、项目许可与第三方声明的 SHA-256。文本统一为 LF。该命令只打印摘要，无需网络或凭据。

完成上述确认后，维护者可将与核对记录对应的摘要保存到受限管理的仓库变量 `SUISEI_ASSETS_SHA256`。留空、值不匹配或素材变化时，预览和正式工作流在签名前停止。普通测试与本地无签名构建不依赖该变量。摘要只核对文件版本，无法证明权属。公开源码不经过发布工作流，也需提前完成同一审查。
