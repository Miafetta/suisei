# 发布流程

## 日常检查

[Desktop tests](../.github/workflows/desktop.yml) 用只读仓库权限执行 Windows x64 和 macOS ARM64 测试。拉取请求、主分支更新和普通手动运行只生成短期测试产物。工作流不会读取发布密钥，也不会向仓库写入标签或 Release。

## 对应关系

| 平台 | 产物 | 验证 |
| --- | --- | --- |
| Windows x64 | `Suisei-<version>-windows-x64-setup.exe` | 7-Zip 检查 NSIS 并读取唯一主程序，检查 PE32+ AMD64、产品与文件版本，以及安装器和主程序的 Authenticode |
| macOS ARM64 | `Suisei-<version>-macos-arm64.dmg` | 校验镜像，仅读挂载，检查标识、版本、可执行文件名、单一 arm64 架构、应用和镜像签名 |
| 二者合并 | `SHA256SUMS` | 最终两包各一行，小写十六进制 SHA-256、两个空格和准确文件名 |

NSIS 引导程序可以是 x86，目标架构以包内主程序为准。Tauri 在封装时写入包类型标记。未签名构建可在启动 makensis 时捕获输入，核对解包主程序与该输入完全相同。若打包后文件恢复通用标记，须逐字节确认只有 `__TAURI_BUNDLE_TYPE_VAR_` 后的 `UNK` 和 `NSS` 不同。其他差异应单独调查。

## 预览版和正式版

[发布工作流](../.github/workflows/release.yml) 仅接受手动触发的现有标签。发布前应将 GitHub Environments 的部署来源限制为受保护的发布标签，并为签名和发布环境启用独立审批。使用 GitHub 托管的一次性 runner。检查标签指向已评审的提交，不将发布密钥放入仓库或普通 Actions 环境。

工作流检查受保护标签、当前提交、默认分支祖先关系和[素材审批摘要](ASSETS.md)。标签必须指向默认分支已包含的提交。构建签名前、创建发布前分别复核标签。变量 `SUISEI_ASSETS_SHA256` 缺失或过期时停止。

### 复用双平台测试结果

正式版通过上述检查后，[校验脚本](../scripts/verified-ci.mjs) 用只读权限查找本仓库推送到 `main` 时触发的 `desktop.yml`。只有标签解析出的完整提交 SHA 与该次运行及两个平台的作业都一致，且同一次尝试中的 Windows x64 和 macOS Apple Silicon 作业、必需测试步骤全部成功，才跳过重复测试。运行摘要会附上复用的 CI 链接。

预览版始终执行双平台测试。正式版遇到查不到记录、多个候选、接口不可用、测试步骤缺失或部分重跑等情况时，会在发布流程内重新运行双平台测试。拉取请求、分叉仓库和手动触发的测试不参与复用。标签、提交或素材审批检查失败仍会停止发布。

无论是否复用测试结果，都需要批准两个打包环境，从标签源码独立编译和封装。最终发布仍需单独审批、复核 `SHA256SUMS` 并生成构建来源证明。普通 CI 的安装包不会进入 Release。

### 环境和签名

仓库管理员需限制 `v*` 标签的创建，禁止更新或删除已有版本标签，禁止强推或删除主分支。将打包环境和最终发布环境限制在版本标签上。单人维护时，由维护者分别核对打包和最终发布的部署请求，允许本人审批。增加维护者后建议改为独立审批。详见 [GitHub 环境保护规则](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)。

- **预览版**选 `preview`，标签为 `vX.Y.Z-preview.N`，N 从 1 开始。环境为 `preview-nsis`、`preview-dmg`。Windows 包未签名，Mac 应用使用临时本机签名，镜像未签名。GitHub 标记为预发布。平台可能阻止安装，不建议用于真实数据。
- **正式版**选 `stable`，标签为 `vX.Y.Z`。两个平台先用 `tauri build --no-bundle` 完成无签名凭据的编译，再在各自签名步骤执行独立的 `tauri bundle`、验签与验包。请保持打包前钩子为空，勿将凭据注入整个作业。
- `windows_signing` 默认选 `unsigned`。预览版只接受这一项。正式版的 `stable-nsis` 环境在该模式下无需证书，安装器和解包后的应用必须都返回 `NotSigned`。
- 仅在正式版明确选择 `authenticode` 时，`stable-nsis` 才提供 `WINDOWS_CERTIFICATE`、`WINDOWS_PASSWORD` 两个机密以及 `WINDOWS_THUMBPRINT` 变量。一次性运行器导入 Base64 PFX，清除证书文件和密码环境变量后封装。安装器与应用都要通过指定证书及时间戳验证。结束时移除临时证书。验证失败时停止发布，不自动降级。
- `macos_signing` 默认选 `ad-hoc`，预览版只接受这一项。正式版的 `stable-dmg` 也可以使用该模式，无需 Apple 凭据。工作流必须验证应用的临时签名，并确认 DMG 未签名。该模式不提供开发者身份认证或 Apple 公证，macOS 可能阻止打开。发布说明自动标注所选模式。
- 正式版可选 `developer-id`。此时 `stable-dmg` 必须提供 Developer ID Application 和 [App Store Connect API 密钥](https://v2.tauri.app/distribute/sign/macos/)。机密为 `APPLE_CERTIFICATE`（Base64 P12）、`APPLE_CERTIFICATE_PASSWORD` 和 `APPLE_PRIVATE_KEY`（Base64 编码的 .p8 私钥）。变量为 `APPLE_SIGNING_IDENTITY`、`APPLE_TEAM_ID`、`APPLE_API_KEY`（Key ID）及 `APPLE_API_ISSUER`（Issuer ID）。私钥只在签名步骤还原到受限临时目录。使用一次性钥匙串和随机导入口令，结束后清理。凭据缺失、应用或镜像验签、团队校验、公证或系统评估失败时终止，不自动切换为临时签名。
- 版本 X.Y.Z 必须与 npm、Cargo、两份锁文件和 Tauri 设置一致。预览序号只出现在标签与发布标题中，须从同一发布取得文件和校验清单。两条通道均需通过双平台测试、构建和验包。仅最终 `release` 环境中的发布作业有仓库写权限。它复算每个输入和复制后文件的摘要，校验最终清单，再核对远端标签和工作区提交。只创建对应现有标签的发布，不自动打标签或替换既有发布。

普通 CI 用默认模式分步编译和封装，演练两包合并、摘要复算和发布说明生成。此过程不创建标签、来源证明或 Release。实际发布时，`release` 作业仅在审批后为两份安装包和 `SHA256SUMS` 生成 GitHub 构建来源证明，再发布核验过的文件。[验证方法](USAGE.md#安装与校验)适用于通过该流程发布的版本。

## 放行清单

- [ ] 核对待公开文件、提交历史、许可文本和标识来源。重新扫描密钥及个人信息，检查解包后文件和内嵌前端资源，排除本机路径。
- [ ] 更新[变更日志](../CHANGELOG.md)和[发布说明](RELEASE_NOTES.md)，说明平台、签名、升级要求和已知风险。
- [ ] 两个平台的原生测试、安装、新旧版互斥、登录项、保留数据升级及卸载演练通过。核验在测试副本中中断、重试和拒绝异常数据的行为。
- [ ] 确认最终分发文件与审批时核验的摘要一致。Windows、Mac 均须核对所选签名模式及发布说明，发布后验证来源证明。预览和测试构建不得改名冒充正式版。

本地 Windows 交付只有一行摘要。不能把它直接用于双平台发布。
