# 测试

按[构建指南](BUILDING.md)安装依赖。用临时用户目录、合成会话和测试数据库运行。不要把日常使用的 Codex、CC Switch 或已有备份复制到测试夹具。

```sh
node --test tests/release.test.mjs
pwsh -NoProfile -File tests/verify-windows.test.ps1
bash tests/verify-macos.test.sh
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
npm test
npx playwright install chromium
npm run test:ui
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --no-default-features -- -D warnings
cargo test --release --locked --manifest-path src-tauri/Cargo.toml
```

Mac 将 `chromium` 换为 `webkit`。普通 CI 的 Release 测试限定为 `--lib`。`npm test` 运行无默认特性的核心，`test:ui` 包含类型检查、生产构建、Playwright 和模拟 IPC。进程锁测试由父用例启动辅助进程。桌面、核心和 Release 配置包含重复测试，不要将数字相加。

`verify-macos.test.sh` 用模拟的工具输出测试两种签名模式及拒绝路径，无需证书，也不会挂载镜像。实际 DMG 和系统签名状态仍需在 Apple Silicon 上验证。

`node --test tests/release.test.mjs` 使用合成的 GitHub 响应验证[正式版测试复用规则](RELEASES.md#复用双平台测试结果)。覆盖完整 SHA 命中、来源不符、缺少平台、跳过步骤、重跑期间记录变化和 API 错误。修改 `desktop.yml` 的矩阵、运行器或测试命令时，同时检查 `scripts/verified-ci.mjs` 中的作业和步骤名称。测试无需令牌，也不会触发发布。

## 回归范围

- 使用合成直连配置、索引和会话头验证中转站无需主账号、切换时只更新服务商、文件头与索引分别保留归属，以及不同来源直接同步到已信任目标。检查 v2 授权完整匹配与去重、密钥轮换、撤销、重启、过期预览、繁忙会话和不完整身份。覆盖中英文 540 × 480 确认流程与风险提示。对应测试见 [Rust](../src-tauri/tests/control/permissions.rs) 和 [Playwright](../tests/permissions.spec.ts)。
- 用 `src-tauri/tests/control/directory.rs` 核对未绑定、退出登录、多工作区、独立登录记录、失效身份、切换服务商、首次预览及授权边界。排序必须保持信任标识与会话不变，重启后能恢复顺序，过期或伪造的列表必须被拒绝。
- 用 `tests/directory.spec.ts` 核对中英文状态、只读浏览、主账号选择、工作区代号字体、鼠标拖动、键盘排序、取消及窄窗口提示。
- 用 v1 设置模拟写入前中断、写入被占用、重复升级、旧信任失效、冲突目录和未知格式。验证新旧两把锁互斥，自启动不随旧授权打开。
- 分别检查原格式和新格式备份，确认损坏或不确定状态下不写入。用旧令牌、错误分类、修改后的清单和重复确认验证恢复保护。
- 在第二次占用检查期间模拟全前值、全后值、清单变化、第二份待恢复记录和新增占用。每次都应拒绝旧动作。分别验证空暂存目录、非空目录缺清单、未知字段、旧设置连续两次迁移失败及补齐副本后重试。
- Windows 测试用内存中的注册表值检查当前用户、全机冲突、引号、路径、参数及系统禁用状态。跨平台使用合成 plist 和模拟读写检查参数、回读失败、重复操作和保存失败回退。原生验收需另查普通与提升权限启动、系统禁用、双进程唤回、升级后删除数据提示的取消与继续分支、静默卸载保护。
- 以窄窗口、中英文、明暗主题、减少动态效果和键盘检查时间消歧、单项删除、选择菜单、焦点返回、撤销信任及提示。紧凑预览中风险说明在首屏，影响数量通过局部滚动查看。
- 运行真实安装生命周期测试时使用一次性系统用户，覆盖首次安装、保留数据升级、重复启动、登录项、登录后后台启动、卸载及重装。检查 Windows WebView2 与 Mac 菜单栏、只读默认值。不要使用生产账号。

## 安装包验收

普通 CI 在 GitHub 托管的临时 Windows 和 Mac 环境执行 [安装测试](../tests/installed.mjs)。脚本要求使用全新配置并拒绝已有应用数据、Codex 或 CC Switch 目录。请勿在个人电脑上运行或模拟托管环境标志。

Windows 检查旧程序冲突和静默安装，比较实际安装与解包的主程序。Mac 从只读挂载的 DMG 复制应用，检查临时签名和直接链接的系统库。两边分别使用合成 v1 设置启动，迁移落盘后中断测试进程，移除应用再重装，检查保留数据、失效登录偏好、后台启动和第二个实例退出。Mac 使用临时应用目录。测试只结束自己启动的进程。

交互式卸载、真实登录后唤起、窗口焦点、从互联网下载后的系统安全提示仍需另行检查。普通 CI 最后在只读作业中合并测试产物并复核摘要与默认发布说明。

## 生成文档截图

先构建前端，再将 `SUISEI_SCREENSHOTS` 设为 `1`，执行 `npx playwright test tests/screenshots.spec.ts`。该测试使用合成快照、固定时钟和本地模拟接口，输出中英文截图到 `docs/assets/`。平时运行不会改写文档截图。

分别检查中文和英文的迁移确认页（`preview`）、同步概览（`overview`）和备份管理（`backups`）。确认页应显示待迁移的 12 个未归档会话。点击确认后，概览应显示未归档会话跟随账号 B，已归档会话仍归主账号 A。截图变化后需重新核对[素材摘要](ASSETS.md)。
