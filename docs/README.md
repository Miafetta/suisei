# Suisei

<p align="center">
  <img src="../src-tauri/icons/icon.png" width="120" alt="Suisei icon">
</p>

<p align="center">
  <a href="https://github.com/Miafetta/suisei/releases"><img src="https://img.shields.io/badge/Version-0.3.0-2762a8" alt="Source version 0.3.0"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/Windows-x64-0078D4?logo=windows" alt="Windows x64">
  <img src="https://img.shields.io/badge/macOS-ARM64-222222?logo=apple" alt="macOS ARM64">
  <img src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Vue-3-42B883?logo=vuedotjs" alt="Vue 3">
</p>

<p align="center">
  English | <a href="../README.md">简体中文</a>
</p>

**Suisei** is a desktop app for migrating local Codex sessions. When you switch accounts or API providers in CC Switch, Suisei applies your approved migration rules so you can pick up where you left off in the same project.

> Suisei is an independent third-party project. It is not affiliated with or endorsed by OpenAI or the teams behind Codex and CC Switch.

## Features

- **Session migration** covers all projects on this computer. With OpenAI, unarchived sessions follow the active account and workspace. With a relay, each session keeps its existing owner.
- **Accounts and API providers** lists the Codex accounts and providers Suisei finds in CC Switch. Choose a primary account and see which configuration is active and which targets you trust.
- **Archived sessions** use OpenAI by default. You can also have them follow unarchived sessions.
- **Migration previews** show the destination account, workspace, API URL and number of affected sessions.
- **Trusted sync targets** accept sessions from any source. Approve your API provider and its sync target separately.
- **Custom ordering** lets you drag trusted sync targets into your preferred order in Settings. Suisei remembers the order after a restart.
- **Local backups** are created before Suisei updates sessions. You can review sync history, manage backups and check recovery options after an interruption.

## Migration example

If your primary account (A) reaches its usage limit while you’re debugging a project, switch to Account B in CC Switch. Approve the migration in Suisei, then reopen the same conversation in Codex to continue debugging.

| Review the migration | Session assignments after migration |
| --- | --- |
| [![Review 12 unarchived sessions moving to Account B](assets/preview-en.png)](assets/preview-en.png) | [![Unarchived sessions now follow Account B and archives stay with Account A](assets/overview-en.png)](assets/overview-en.png) |

In this example, 12 unarchived sessions move to Account B. Archived sessions stay with Account A. Both screenshots use simulated data.

## Installation

Download the installer for your platform and the matching `SHA256SUMS` from [GitHub Releases](https://github.com/Miafetta/suisei/releases). If no stable release is available yet, you can [build from source](BUILDING.md).

- **Windows x64** builds use an NSIS installer and require the WebView2 Runtime.
- **macOS ARM64** builds ship as a DMG for Apple Silicon Macs running macOS 14 or later.

By default, the Windows installer and app are unsigned. The macOS app has an ad-hoc signature, the DMG is unsigned, and Apple has not notarized the build. Your system may block installation or launch. Check the release notes and [verify the checksum and build provenance](USAGE.md) before installing. If you’re upgrading from Codex Provider Sync, keep your app data and follow the [upgrade guide](MIGRATION.md).

## Quick start

### Set up sync

> On macOS, Suisei starts in read-only mode by default. Select **Allow changes…** in **Overview** before setting up sync.

1. Make an independent backup of your local sessions. Disable other session sync tools and turn off **Unify Codex session history** in CC Switch.
2. Select a direct connection in CC Switch.
3. For OpenAI, open **Overview**, select **Choose primary account**, check the account and workspace, then select **Set as primary**. For a relay, verify the provider and endpoint and select **Trust provider**. A relay works without an OpenAI login or a primary account.
4. Select **Review sync target** and check the archive rule and affected sessions before approving sync.

To change your primary account, open **Accounts and API providers** in **Settings**. This only affects OpenAI sync.

### Switch accounts or providers

1. Switch accounts or API providers in CC Switch. Suisei supports direct connections it can verify. Proxy takeover, aggregated routing and failover are unsupported.
2. When auto-sync is on, Suisei syncs directly to trusted targets. Review new targets before syncing. A new key or endpoint requires a new approval.
3. When Suisei shows **Sessions are up to date**, return to your project in Codex and open the original conversation. Reopen the session if it still shows old content.

Relay sync changes the provider and preserves the ownership recorded in each file and index row. It cannot recover ownership overwritten by an earlier sync. See the [usage guide](USAGE.md).

## Privacy

Suisei processes sessions and backups locally. It does not upload conversations or sync across devices. **Other accounts on this computer may see migrated sessions.**

When you continue a conversation through a third-party API, Codex may send loaded messages to that provider even if auto-sync is paused. Only share content you’re authorized to share, and keep local backups private. See the [privacy guide](PRIVACY.md).

## Developer documentation

The detailed guides are in Simplified Chinese.

- [Build from source](BUILDING.md)
- [Run the tests](TESTING.md)
- [Release workflow](RELEASES.md)
- [Changelog](../CHANGELOG.md)

## Contributing

Read the [contributing guide](../CONTRIBUTING.md) before opening an issue or pull request. Use synthetic data in public reports. Never include real sessions, credentials or backups. Report security issues privately under the [security policy](../SECURITY.md).

## License

[MIT License](../LICENSE) © 2026 Miafetta, including the Suisei twin-comet icon.

The OpenAI icon in the provider list comes from Simple Icons 14.15.0 and identifies the service. The OpenAI name and logo belong to OpenAI. The source license grants no trademark rights. See [third-party notices](THIRD_PARTY_NOTICES.md) for dependencies, attribution and trademark risks.
