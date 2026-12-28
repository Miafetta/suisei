import type { BackupEntry, NoticePayload, ResolvedLanguage, Rule, WireSnapshot } from './contract'

export type ErrorContext = 'default' | 'connect' | 'bind' | 'repair' | 'recovery' | 'commit' | 'sync' | 'scan' |
  'repairCommit' | 'retention' | 'cleanup' | 'deleteBackup'

const zh = {
  'nav.home': '同步概览',
  'nav.history': '同步记录',
  'nav.backups': '备份管理',
  'nav.expand': '展开侧边栏',
  'nav.collapse': '收起侧边栏',
  'nav.drawerOpen': '打开侧边栏',
  'nav.drawerClose': '关闭侧边栏',
  'nav.back': '后退',
  'nav.forward': '前进',
  'window.minimize': '最小化',
  'window.maximize': '最大化',
  'window.restore': '还原',
  'window.close': '收起到托盘',
  'window.failure': '窗口操作失败，请重试。',
  'home.syncNow': '检查变更',
  'home.automatic': '自动同步已开启',
  'home.follow': '跟随当前登录的账号',
  'home.destinationsNext': '同步后的会话归属',
  'home.conflict': '暂时无法安全恢复',
  'home.checkConflict': '查看恢复详情',
  'home.pending': '待同步',
  'settings.sync': '账号与同步',
  'api.review': '核对 API 服务商',
  'api.grant': '信任服务商',
  'api.revoke': '撤销服务商信任',
  'api.manage': '管理',
  'api.grantNote': '仅信任当前目录下的这项直连配置。更换 OpenAI 账号不影响服务商信任。会话归属和跨账号迁移需另行授权。',
  'api.noSync': '本次操作不会迁移会话或开启自动同步。',
  'api.revokeNote': '将同时撤销这项配置下所有会话归属和迁移授权。正在使用此目标时将暂停自动同步，已同步的会话会保留。',
  'api.revokeOwner': '仅撤销此归属及其迁移授权。服务商仍受信任，可在「账号与 API 服务商」中管理。',
  'api.stale': '服务商配置已变更，请刷新后重试。',
  'api.required': '请先核对当前直连地址并信任服务商。此操作不会同步会话。',
  'api.trusted': '已信任 API 服务商',
  'api.revoked': '已撤销服务商信任',
  'api.ownerPending': '当前归属待授权',
  'api.ownerGranted': '当前归属已授权',
  'api.ownerTitle': '确认会话归属',
  'api.ownerHint': '服务商已信任。请核对本地会话归属和归档规则，授权后才能自动同步。',
  'api.ownerAction': '授权并同步',
  'api.ownerOnly': '授权并开启自动同步',
  'transfer.title': '确认跨账号迁移',
  'transfer.hint': '检测到新的账号或工作区迁移方向。请核对后再同步。',
  'transfer.scope': '授权仅适用于此同步目标和所列迁移方向。反向迁移或新增来源需要重新确认。',
  'transfer.partial': '来源身份不完整，仅授权本次',
  'transfer.consent': '我同意按以上方向迁移会话',
  'transfer.action': '确认迁移并同步',
  'transfer.review': '请核对迁移方向并勾选授权。',
  'api.importFailed': '未能保存旧版服务商授权',
  'api.importRetry': '旧记录仍保留。请检查设置目录是否可写，然后刷新重试。',
  'owner.review': '先确认会话归属',
  'owner.note': '仅保存本次选择的归属和归档规则，自动同步将暂停。跨账号迁移需另行确认。',
  'owner.save': '仅授权归属',
  'owner.saved': '会话归属已授权。自动同步已暂停，请核对迁移方向。',
  'transfer.clear': '仅撤销迁移授权',
  'transfer.clearNote': '保留此目标和会话归属，撤销全部已授权的迁移方向。若此目标正在使用，自动同步将暂停。',
  'transfer.cleared': '已撤销迁移授权',
  'transfer.savedCount': '已授权的迁移方向',
  'catalog.title': '账号与 API 服务商',
  'catalog.accounts': 'Codex 账号',
  'catalog.providers': 'API 服务商',
  'catalog.choose': '选择主账号',
  'catalog.save': '设为主账号',
  'catalog.setup': '主账号用于存放固定归档的会话。选好后，再确认同步目标。',
  'catalog.subtitle': '选择主账号不会切换登录，也不会同步会话。',
  'catalog.hint': '默认将归档会话固定到主账号。仅可选择已核对身份的 Codex 账号。',
  'catalog.change': '保存后自动同步将暂停。请重新核对会话归属，API 服务商信任不受影响。',
  'catalog.saved': '已设置主账号，自动同步仍处于暂停状态。',
  'catalog.approval': '请核对同步目标和归档规则。确认信任后才会开启自动同步。',
  'catalog.direct': '请先在 CC Switch 确认当前直连配置，再选择主账号。',
  'catalog.verified': '已信任',
  'catalog.untrusted': '未信任',
  'catalog.unknown': '身份待核对',
  'catalog.recheck': '无法核对身份，请在 CC Switch 中检查此账号后刷新。',
  'catalog.retained': '已保留原主账号，当前无法核对资料',
  'catalog.empty': '尚未发现 Codex 账号。请在 CC Switch 登录后刷新。',
  'catalog.noApi': '未发现 Codex API 服务商。',
  'catalog.unsupported': '无法核对直连地址',
  'catalog.partial': '部分资料无法读取，请检查 CC Switch 的账号和数据库。',
  'catalog.info': '请在 CC Switch 切换账号或服务商。切换账号不影响服务商信任。会话归属需单独授权。',
  'catalog.changed': '账号资料有变，请刷新后重新选择。',
  'sort.start': '排序',
  'sort.finish': '完成',
  'sort.move': '移动',
  'sort.hint': '拖动右侧手柄或用上下方向键调整顺序。',
  'sort.note': '仅调整显示顺序，不影响信任或同步设置。',
  'sort.changed': '信任列表已更新，请取消后重新排序。',
  'settings.general': '通用',
  'settings.unbound': '请在「同步概览」绑定主账号。',
  'settings.theme': '外观',
  'theme.light': '浅色',
  'theme.dark': '深色',
  'diagnostics.checks': '连接与账号',
  'diagnostics.connection': 'CC Switch 配置',
  'diagnostics.direct': '直连',
  'diagnostics.mode': '连接方式',
  'diagnostics.repair.hintShort': '检查可能导致中转站续聊失败的无效引用。',
  'diagnostics.repair.errorDetail': '只修复列表中的无效引用（rs_gw_0），保留会话消息。',
  'diagnostics.provider': '供应商',
  'history.empty': '暂无带备份的同步或修复记录。',
  'history.readFailed': '无法读取同步记录。请检查备份目录是否可访问。',
  'history.note': '删除备份也会移除对应的同步或修复记录。',
  'history.title': '记录详情',
  'history.time': '完成时间',
  'history.today': '今天',
  'history.yesterday': '昨天',
  'backups.readFailed': '无法读取备份。请检查 Suisei 备份目录的访问权限。',
  'backups.note': '备份保存在本机，可能包含私人对话。请勿分享。',
  'backups.storage': '本地存储',
  'backups.clean': '保留期限',
  'backups.done': '已完成的备份',
  'backups.recent': '仅显示最近 100 份备份',
  'history.recent': '仅显示最近 100 条记录',
  'backups.locked': '上次操作中断。请先在「同步概览」检查恢复状态。',
  'backups.cleanCount': '保留数量',
  'backups.cleanRule': '已关闭自动清理。',
  'backups.reveal': '在文件资源管理器中显示',
  'backups.revealMac': '在访达中显示',
  'backups.delete': '删除备份',
  'backups.latestProtected': '至少保留最近一份可用备份。',
  'backups.deleteBusy': '当前操作结束后再试。',
  'preview.auto': '确认后将开启自动同步。',
  'preview.resume': '确认后将恢复自动同步。',
  'preview.target': '供应商',
  'preview.paused': '处理后，自动同步将暂停。',
  'preview.noop': '本次不更改会话。',
  'preview.repairEmpty': '所选会话中没有可修复的记录。',
  'preview.trust': '信任并同步',
  'preview.trustOnly': '信任并开启自动同步',
  'preview.files': '会话文件',
  'preview.entries': '索引记录',
  'preview.apiKeyNote': '更换 API Key 或直连地址后，需重新核对服务商和会话归属。',
  'preview.allProjectsNote': '涵盖所有项目的未归档会话，归档按所选规则处理。',
  'nav.settings': '设置',
  'nav.diagnostics': '诊断工具',
  'nav.refresh': '刷新状态',
  'nav.close': '关闭',
  'nav.skip': '跳到主要内容',
  'nav.primary': '主导航',
  'browser.offlineTitle': '请使用桌面应用',
  'browser.offlineBody': '浏览器预览无法读取本机会话。',
  'connect.loadingTitle': '正在读取本地状态',
  'connect.failedTitle': '无法连接同步服务',
  'connect.failedBody': '请从系统托盘退出 Suisei，然后重新打开应用。',
  'connect.retry': '重试',
  'error.malformed': '无法确认操作结果。请先核对当前状态，避免重复操作。',
  'error.malformedConnect': '无法读取本地状态。请重新打开应用。',
  'error.unknown': '无法确认操作结果。请先查看「同步概览」。',
  'status.setup': '绑定主账号',
  'status.readonly': '只读模式',
  'status.paused': '自动同步已暂停',
  'status.waiting': '新同步目标待确认',
  'status.confirm': '同步目标待确认',
  'status.synced': '会话已同步',
  'status.error': '同步遇到问题',
  'status.recovery': '上次更新中断',
  'status.working': '正在同步会话',
  'hint.setup': '在 CC Switch 选择 OpenAI 直连，再登录 Codex。',
  'hint.readonly': '只读模式下无法同步、修复会话、执行恢复或删除备份。',
  'hint.ready': '稍后会自动同步。',
  'disk.warning': '可用空间不足 1 GB。请腾出空间，保留恢复所需的备份。',
  'disk.low': '磁盘空间不足。请腾出空间后重新预览。',
  'plan.failed': '无法核对会话文件。请等 Codex 保存完会话后重试。',
  'hint.paused': '已同步的会话和备份会保留。',
  'hint.waiting': '确认前不会按新设置同步。',
  'hint.error': '无法确定同步状态。请重新检查本机配置。',
  'hint.recovery': '请检查上次更新是否完成。',
  'hint.pausedUntrusted': '确认此目标后会恢复自动同步。',
  'routes.label': '会话归属',
  'routes.active': '未归档会话',
  'routes.archive': '已归档会话',
  'routes.endpoint': 'API 地址',
  'routes.endpointHidden': 'API 地址含敏感信息，已隐藏',
  'routes.endpointRedacted': '已隐藏路径中的敏感片段',
  'routes.host': '主机',
  'routes.routeOpenai': 'OpenAI',
  'routes.routeCustom': '中转站',
  'routes.fixed': '固定到主账号',
  'routes.follow': '跟随未归档会话',
  'identity.unknown': '未识别',
  'identity.source': '账号来源',
  'identity.current': '当前 OpenAI 账号',
  'identity.workspace': '工作区代号',
  'identity.last': '上次识别的 OpenAI 账号',
  'identity.lastNote': '仅使用 API Key，归属沿用上次识别的 OpenAI 账号。',
  'identity.primary': '使用主账号',
  'identity.primaryNote': '没有最近使用的 OpenAI 账号记录，使用主账号。',
  'identity.none': '未识别到 OpenAI 账号',
  'stats.active': '未归档',
  'stats.archived': '已归档',
  'actions.preview': '查看同步目标',
  'actions.pause': '暂停自动同步',
  'actions.resume': '恢复自动同步',
  'actions.enableWrites': '允许修改数据…',
  'meta.lastSync': '上次成功操作',
  'meta.backup': '备份总大小',
  'meta.free': '可用空间（各磁盘最小值）',
  'scope.loaded': '若 Codex 仍显示旧内容，请重新打开该会话。',
  'scope.context': '通过中转站续聊时，Codex 仍可能将已加载的消息发给中转站。',
  'scope.note': 'Suisei 仅在本机更新归属，不上传对话。本机其他账号也可能看到这些会话。',
  'common.working': '正在处理…',
  'common.days': '天',
  'settings.account.title': '主账号与工作区',
  'settings.account.primary': '主账号',
  'settings.account.primaryUnknown': '未绑定主账号',
  'settings.account.login': '当前 OpenAI 账号',
  'settings.account.loginUnknown': '未识别到 OpenAI 直连账号',
  'settings.account.bind': '预览主账号变更',
  'settings.account.bindSame': '当前账号就是主账号。',
  'settings.account.wait': '同步完成后可更换主账号。',
  'settings.changesBlocked': '正在同步。完成后可更改这些设置。',
  'settings.account.tip': '确认后会更换主账号并开启自动同步。',
  'settings.account.local': '姓名和邮箱从 CC Switch 自动补全，缓存只保存在本机。无法核对时沿用缓存。撤销该账号在此工作区的最后一项信任或更换数据目录，会清除 Suisei 中的对应缓存。',
  'settings.account.bindHint': '要更换主账号，请在 CC Switch 选择 OpenAI 直连，再登录新账号。',
  'settings.rule.followTitle': '跟随未归档会话',
  'settings.rule.followDesc': '归档会随未归档会话一起切换，原账号的归档列表可能为空。',
  'settings.rule.fixedTitle': '固定到主账号',
  'settings.rule.fixedDesc': '切换账号后，回到主账号查看归档。',
  'settings.paths.title': '本地数据位置',
  'settings.paths.home': 'Codex 数据目录',
  'settings.paths.cc': 'CC Switch 数据库目录',
  'settings.paths.unknown': '未读取',
  'settings.paths.pick': '更改目录…',
  'settings.paths.reset': '两项均恢复默认',
  'settings.paths.desc': '实际位置改变时，确认后才会切换目录。',
  'settings.paths.review': '切换数据目录并重置设置？',
  'settings.paths.commit': '切换目录并重置设置',
  'settings.paths.sqlite': 'Codex 索引目录',
  'settings.paths.auto': '自动检测',
  'settings.paths.warning': '切换后会暂停自动同步，清除主账号绑定、信任记录和账号缓存，并重置归档和备份保留规则。会话留在原目录，备份保存在 Suisei 中。',
  'preview.editSelection': '返回修改',
  'diagnostics.repair.selectionChanged': '扫描结果或同步目标已变化。请重新核对勾选的会话。',
  'settings.autostart.title': '登录系统时启动',
  'settings.language.title': '界面语言',
  'language.system': '跟随系统',
  'language.zh': '简体中文',
  'language.en': 'English',
  'settings.trusts.title': '已信任的同步目标',
  'settings.trusts.desc': '自动同步仅适用于已授权的会话归属和迁移方向。',
  'settings.trusts.scopeDetail': '此处管理会话归属和迁移授权。API 服务商信任请在「账号与 API 服务商」中管理。',
  'settings.trusts.empty': '还没有已信任的同步目标。',
  'settings.trusts.revoke': '撤销信任',
  'settings.trusts.confirmTitle': '撤销这个同步目标的信任？',
  'settings.trusts.confirmCurrentActive': '撤销后将立即暂停自动同步。已同步的会话会保留，再次使用此目标前需要确认。',
  'settings.trusts.confirmCurrentPaused': '自动同步将保持暂停。已同步的会话会保留，再次使用此目标前需要确认。',
  'settings.trusts.confirmOther': '下次同步到此目标前需要重新确认。已同步的会话会保留。',
  'settings.trusts.confirming': '撤销信任',
  'settings.trusts.saved': '同步目标',
  'settings.trusts.current': '当前',
  'settings.trusts.owner': '本地会话归属',
  'settings.trusts.missingUrl': '完整 API 地址不可用',
  'settings.trusts.follow': '归档跟随未归档会话',
  'settings.trusts.fixed': '归档固定到主账号',
  'identity.missing': '姓名和邮箱暂不可用',
  'diagnostics.recovery.open': '检查中断情况',
  'diagnostics.recovery.unavailable': '没有待处理的中断记录。',
  'diagnostics.recovery.conflict': '无法确认恢复是否会覆盖新消息。',
  'diagnostics.retention.offDays': '不限天数',
  'diagnostics.retention.offCount': '不限份数',
  'diagnostics.repair.title': '会话修复',
  'diagnostics.repair.scanFailed': '扫描未完成。请关闭并重新打开「会话修复」。',
  'diagnostics.repair.rescanFailed': '复查失败。请关闭后重新打开「会话修复」复查，无需重复修复。',
  'diagnostics.repair.allSkipped': '未完成任何会话的检查。',
  'diagnostics.repair.blockedRecovery': '先处理上次中断的更新。',
  'diagnostics.repair.blockedWorking': '请等同步完成。',
  'diagnostics.repair.blockedUntrusted': '先在「同步概览」确认同步目标。',
  'diagnostics.repair.blockedPrimary': '先在「同步概览」绑定主账号。',
  'diagnostics.repair.blockedRule': '先确认当前同步目标。',
  'repair.progress.scan': '正在扫描会话',
  'repair.progress.counting': '正在统计会话数…',
  'repair.progress.repair': '正在修复会话',
  'sync.progress.check': '正在检查会话',
  'sync.progress.sync': '正在同步会话',
  'recovery.none': '未发现中断记录',
  'recovery.before': '上次更新没有生效。',
  'recovery.after': '上次更新已全部生效。',
  'recovery.mixed': '上次更新只完成了一部分。',
  'recovery.conflict': '无法确认恢复是否会覆盖新消息。可能有会话正在使用，或文件、索引与备份不一致。',
  'recoveryAction.before': '确认后将结束检查，会话保持不变。',
  'recoveryAction.after': '确认后将保留已完成的更改。',
  'recoveryAction.mixed': '只撤销上次更新中已生效的部分。',
  'recoveryAction.conflict': '请保留原文件和备份，不要手动覆盖会话。若会话正在使用，等它空闲后再查看状态。',
  'preview.title.sync': '同步这些会话？',
  'preview.title.syncTrust': '允许此目标自动同步？',
  'preview.title.syncTrustOnly': '信任此目标并开启自动同步？',
  'preview.title.syncResume': '恢复自动同步？',
  'preview.title.syncNoop': '无需同步',
  'preview.title.bind': '将此账号设为主账号？',
  'preview.title.rebind': '更换主账号？',
  'preview.title.rule': '更改归档规则？',
  'preview.title.repair': '修复所选会话？',
  'preview.title.retention': '更改自动清理设置？',
  'preview.title.retentionOff': '关闭自动清理？',
  'preview.title.recovery': '检查中断情况',
  'preview.title.recoveryMixed': '撤销上次未完成的更新？',
  'preview.title.recoveryConflict': '暂时无法安全恢复',
  'preview.title.deleteBackup': '删除这份备份？',
  'preview.close': '取消预览',
  'preview.cancel': '取消',
  'preview.closeOnly': '关闭',
  'preview.confirm.sync': '同步会话',
  'preview.confirm.bind': '绑定并开启自动同步',
  'preview.confirm.rebind': '更换并开启自动同步',
  'preview.confirm.rule': '应用规则',
  'preview.confirm.ruleEnable': '信任并应用规则',
  'preview.confirm.ruleResume': '应用并恢复自动同步',
  'preview.confirm.retention': '保存设置',
  'preview.confirm.recovery': '撤销上次更新',
  'preview.confirm.recoveryFinish': '结束检查',
  'preview.confirm.deleteBackup': '删除备份',
  'preview.stale': '预览已失效。请关闭后重新查看变更。',
  'preview.tokenMissing': '无法确认这次预览。请重新查看变更。',
  'preview.safeNote': '更新会话前会在本机备份。',
  'preview.bindBefore': '原主账号',
  'preview.bindAfter': '新主账号',
  'preview.ruleBefore': '当前规则',
  'preview.ruleAfter': '新规则',
  'preview.repairNote': '修复前会在本机备份。只移除无效引用，不改消息正文或会话归属。',
  'preview.retentionBefore': '当前设置',
  'preview.retentionAfter': '新设置',
  'preview.retentionDays': '保留期限',
  'preview.retentionCount': '保留数量',
  'preview.retentionZero': '本次不删除备份。',
  'preview.retentionNote': '对应的同步记录也会删除，无法撤销。',
  'preview.backupSize': '备份大小',
  'preview.deleteBackupScope': '对应的同步记录也会删除。现有会话不受影响。',
  'preview.deleteBackupIrreversible': '删除后无法撤销。',
  'preview.deleteBackupUnavailable': '找不到这份备份。请关闭预览，重新核对备份列表。',
  'dialog.writeTitle': '允许以后修改本机数据？',
  'dialog.writeConfirm': '允许修改',
  'dialog.writeBody': '此预览版尚未在 Mac 真机上验证。允许后可同步、修复和恢复会话，也可删除备份。重启后许可仍然有效。新目标仍需单独确认。',
  'settings.account.bindFirst': '预览同步设置',
  'setup.bindHint': '默认情况下，归档会话留在这个 OpenAI 账号，未归档会话随账号切换。',
  'setup.bindApiKeyHint': '仅用 API Key 时，优先使用最近识别的 OpenAI 账号。没有记录时使用主账号。',
  'hint.sessionsBusy': '部分会话需要等待，空闲后会自动重试。',
  'preview.bindRule': '归档规则',
  'preview.refreshing': '正在更新预览…',
  // Errors
  'error.loginMissing': '没有读取到 OpenAI 登录信息。请在 Codex 中登录。',
  'error.loginInvalid': '无法核对本地登录信息。请在 Codex 检查当前登录。',
  'error.authUntrustedStore': '当前登录凭据的保存方式不受支持。此版本只读取本地登录文件。',
  'error.authWorkspaceMismatch': '登录信息中的工作区不一致。请在 Codex 核对当前工作区。',
  'error.authManagedMarker': '无法确认 CC Switch 当前使用的 OpenAI 账号。请在 CC Switch 重新选择该账号。',
  'error.authLiveMismatch': '无法核对 CC Switch 和 Codex 的登录信息。请检查两边选用的账号。',
  'error.authUnknownMode': '无法识别当前登录方式。请核对 Codex 的登录设置。',
  'error.loginUnconfirmed': '无法确认会话使用哪个账号。请核对 CC Switch 中的供应商和 Codex 登录账号。',
  'error.providerUnconfirmed': '无法确认当前供应商。请在 CC Switch 选择一个直连供应商。',
  'error.providerUnconfirmedBind': '绑定主账号需要 OpenAI 直连。请先在 CC Switch 选择 OpenAI。',
  'error.primaryRequired': '请先在「同步概览」绑定主账号。',
  'error.targetUnconfirmed': '请先在「同步概览」确认同步目标。',
  'error.ccMissing': '找不到 CC Switch 数据。请先启动 CC Switch 并选择 Codex 供应商。',
  'error.ccSettings': '无法读取 CC Switch 设置。请打开 CC Switch，等它启动完成。',
  'error.ccUnifiedHistory': '请在 CC Switch 关闭「统一 Codex 会话历史」，再同步。',
  'error.ccConflict': 'CC Switch 和 Codex 的配置还不一致。请等切换完成。',
  'error.ccDatabase': '无法读取 CC Switch 数据库。请核对数据库目录，不要删除数据库。',
  'error.directoryMissing': '找不到 Codex 数据目录。请先启动一次 Codex。',
  'error.directoryInvalid': '数据目录不可用。请检查目录是否存在且可读取。',
  'error.sqliteInvalid': '找不到可用的会话索引目录。请检查 Codex 的索引目录设置。',
  'error.codexPathInvalid': '请选择包含 config.toml 的 Codex 目录。',
  'error.ccPathInvalid': '请选择包含 cc-switch.db 的 CC Switch 数据库目录。',
  'error.directoryConflict': 'CC Switch 和 CODEX_HOME 指向不同的 Codex 目录。请核对要使用的目录。',
  'error.pathRedirected': '路径指向了其他位置。请核对实际的本地目录，保留原文件。',
  'error.configMissing': '找不到 Codex 配置文件。请在 CC Switch 重新选择供应商。',
  'error.configInvalid': '无法读取 Codex 配置。请在 CC Switch 重新应用当前配置。',
  'error.configProfile': '当前使用了 Codex 配置档案（profile）。请选择不使用配置档案的直连供应商。',
  'error.configRedirect': '无法确认实际使用的 API 地址。请核对 CC Switch 的直连设置。',
  'error.providerAuthBinding': '无法核对 OpenAI 账号的关联信息。请在 CC Switch 重新关联此账号。',
  'error.providerManaged': '这类供应商配置暂不支持同步。请选择可核对的直连供应商。',
  'error.providerMissingCurrent': '未找到当前供应商。请在 CC Switch 为 Codex 选择供应商。',
  'error.providerMissingEndpoint': '找不到中转站的 API 地址。请在 CC Switch 核对地址。',
  'error.providerApiKeyMissing': '未读取到 API Key。请在 CC Switch 检查所选中转站的密钥。',
  'error.providerWireApi': '当前接口类型不受支持。请选择使用 Responses API 的中转站。',
  'error.endpointProviderMismatch': 'CC Switch 与 Codex 的 API 地址不同。请在 CC Switch 重新应用当前配置。',
  'error.providerKindMismatch': 'CC Switch 和 Codex 选择的供应商类型不同。请核对当前供应商。',
  'error.providerConfig': '无法确认供应商配置。请在 CC Switch 核对当前直连供应商。',
  'error.endpointLocal': '此地址不能用于直连同步。请核对中转站的远程 API 地址。',
  'error.endpointInvalid': '请使用不含用户名、密码、查询参数或片段的 HTTP 或 HTTPS 地址。',
  'error.routingTakeover': 'CC Switch 正在代理 Codex。请先关闭代理接管并切回直连。',
  'error.routingFailover': '无法确认直连。请在 CC Switch 选择单个直连供应商。',
  'error.routingConfigUnreadable': '无法读取 CC Switch 的代理设置。请检查数据库目录。',
  'error.routingStateVersion': '无法识别 CC Switch 的连接状态格式。请核对应用版本。',
  'error.routingState': '无法核对 CC Switch 的连接方式。请在 CC Switch 重新选择 Codex 供应商。',
  'error.routingRecovery': 'CC Switch 的连接状态需要恢复。请先在 CC Switch 完成恢复。',
  'error.previewExpired': '预览已过期。请重新查看变更。',
  'error.previewChanged': '变更范围已更新。请重新核对会话归属。',
  'error.targetChanged': '当前同步目标已变化。请核对新的会话归属。',
  'error.tokenInvalid': '这次确认已失效，请重新检查。',
  'error.previewInvalid': '这次确认已失效。请重新查看变更。',
  'error.paused': '自动同步已暂停。请先核对目标，再恢复自动同步。',
  'error.readonly': '当前为只读模式。要修改数据，请先在「同步概览」允许修改。',
  'error.recoveryNeeded': '上次更新中断。请先在「同步概览」检查中断情况。',
  'error.recoveryConflict': '无法确认能否安全恢复。请保留原文件和备份，先核对恢复状态。',
  'error.recoveryFailed': '无法确认是否已撤销全部更改。请保留原文件和备份，先检查恢复状态。',
  'error.recoveryMarkFailed': '未能记录处理结果。请核对恢复状态，不要重复执行。',
  'error.recoveryChanged': '恢复状态已变化。请重新检查中断情况。',
  'error.recoveryMissing': '这条中断记录已不可用。请重新检查恢复状态。',
  'error.sessionsBusy': '有会话正在使用，操作未能开始。请等会话空闲后重试。',
  'error.sessionsBusyRepair': '所选会话正在使用。请等会话空闲后重新扫描。',
  'error.sessionsBusyRecovery': '会话正在使用。请等会话空闲后重新检查恢复状态。',
  'error.sessionsUnavailable': '无法读取会话列表或使用状态。请检查 Codex 数据目录的读取权限。',
  'error.syncBusy': '另一项操作正在进行，请稍后再试。',
  'error.lockUnavailable': '无法核对会话是否正在使用。请检查数据目录和访问权限。',
  'error.sessionMissing': '找不到部分所选会话。请重新打开「会话修复」扫描。',
  'error.noRepairs': '所选会话中没有可修复的记录。',
  'error.repairInvalid': '所选会话无法核对。请重新扫描并选择。',
  'error.databaseUnavailable': '无法读取 Codex 会话索引。请检查索引所在目录的读取权限。',
  'error.indexVerifyFailed': '未能核对会话索引。请先检查同步和恢复状态，再决定是否重试。',
  'error.backupCorrupt': '备份未通过检查。请保留原文件和备份，不要手动覆盖会话。',
  'error.storageUnavailable': '无法读取磁盘信息。请检查会话和备份目录是否可用。',
  'error.backupMigration': '旧目录里还有备份。请暂停同步并退出 Suisei，核对并迁移旧备份后再打开。',
  'error.backupUnavailable': '无法使用这份备份。请保留备份，检查磁盘空间和目录权限。',
  'error.cleanupFailed': '清理未完成，部分备份可能已删除。请核对备份列表，不要手动删除剩余文件。',
  'error.revealFailed': '找不到或无法打开这份备份的位置。请核对备份列表。',
  'error.fileInvalid': '无法核对会话文件和索引。请保留原文件，检查数据目录。',
  'error.fileBusy': '会话正在被更新，请稍后重试。',
  'error.fileBusyRetry': '会话正在更新，稍后会自动重试。',
  'error.commitUncertain': '无法确认更改是否已保存。请先检查中断情况，保留现有会话和备份。',
  'error.rollbackFailed': '无法确认是否已撤销全部更改。请保留原文件和备份，先检查恢复状态。',
  'error.writeFailed': '无法确认上次更新的结果。请先在「同步概览」检查是否有中断记录。',
  'error.settingsWriteFailed': '设置未保存。请检查可用空间和应用数据目录的写入权限。',
  'error.settingsWriteAfterCommit': '设置未保存，会话可能已更新。请先核对会话和同步状态。',
  'error.recoveryPauseFailed': '无法保存暂停设置，尚未执行恢复。请检查可用空间和应用数据目录的写入权限后重试。',
  'error.settingsUnreadable': '无法读取应用设置。请保留现有设置文件，检查访问权限。',
  'error.migrationConflict': '新旧应用目录都有数据。请保留两份数据，核对设置和备份后再试。',
  'error.alreadyRunning': '同步服务无法启动。请检查应用是否已在运行。',
  'error.appDirectoryUnavailable': '无法访问应用数据目录。请检查目录权限。',
  'error.unsupportedAction': '当前版本不支持此操作。',
  'error.invalidRequest': '无法执行此操作，请重新选择。',
  'error.trustMissing': '这条信任记录已不存在。请重新查看已信任的同步目标。',
  'error.unavailable': '同步服务暂时不可用。若一直无法连接，请重新打开应用。',
  'error.autostartFailed': '无法确认自启动设置是否已更改。请核对系统启动项。',
  'error.pickerFailed': '无法打开目录选择窗口。请检查文件访问权限后重试。',
  'error.invalidPath': '无法使用所选目录。请选择可访问的本地目录。',
  'preview.title.ruleTrust': '信任此目标并更改归档规则？',
  'preview.trustScope': '自动同步仅适用于已授权的归属和迁移方向。',
  'preview.busyOnly': '这些会话或关联会话正在使用，空闲后会自动重试。',
  'preview.confirm.recoveryKeep': '保留更改并结束检查',
  'preview.retentionOff': '以后不会自动删除备份。',
  'identity.unbound': '尚未绑定主账号',
  'identity.checkAccounts': '如有账号资料缺失，请在 CC Switch 核对对应的 OpenAI 账号和工作区。',
  'settings.trusts.more': '更多操作',
  'readonly.archive': '只读模式下不能更改归档规则。',
  'readonly.account': '只读模式下不能更换主账号。',
  'readonly.repair': '只读模式下不能修复会话。',
  'readonly.backups': '只读模式下不能更改保留规则或删除备份。',
  'readonly.delete': '只读模式下不能删除备份。',
  'readonly.enable': '可在「同步概览」允许修改。',
  'backups.protected': '已保护',
  'connect.failedMac': '请从菜单栏退出 Suisei，然后重新打开应用。',
  'error.routingPending': '暂时无法确认 Codex 是否直连。请等 CC Switch 完成切换。若仍未恢复，请检查代理接管设置。',
  'error.previewRepair': '修复预览已失效。请重新打开「会话修复」扫描会话。',
  'error.previewDelete': '备份预览已失效。请重新选择要删除的备份。',
  'error.previewRetention': '清理范围需要重新确认。请重新选择保留规则。',
  'error.previewRecovery': '恢复状态已变化。请在「同步概览」重新检查。',
  'error.updatedNotSaved': '会话已更新，但未能保存同步设置。请先核对会话和同步状态。',
  'error.repairedNotSaved': '会话已修复，但未能保存操作时间。请重新扫描，无需重复修复。',
  'error.repairUncertain': '设置未保存，修复可能已生效。请先重新扫描。',
  'error.deletedNotSaved': '备份和对应的同步记录已删除，但保留规则未保存。请核对备份列表后再设置。',
  'error.retentionUncertain': '保留规则未保存，部分备份可能已删除。请先核对备份列表。',
  'error.backupProtected': '这是最近一份可用备份，不能删除。',
  'error.deleteIncomplete': '删除未完成。请先核对备份列表。',
}
export type CopyKey = keyof typeof zh
export type Translate = (key: CopyKey) => string

const en: Record<CopyKey, string> = {
  'nav.home': 'Overview',
  'nav.history': 'Sync history',
  'nav.backups': 'Backups',
  'nav.expand': 'Expand sidebar',
  'nav.collapse': 'Collapse sidebar',
  'nav.drawerOpen': 'Open sidebar',
  'nav.drawerClose': 'Close sidebar',
  'nav.back': 'Back',
  'nav.forward': 'Forward',
  'window.minimize': 'Minimize',
  'window.maximize': 'Maximize',
  'window.restore': 'Restore',
  'window.close': 'Hide in system tray',
  'window.failure': 'Couldn’t change the window. Try again.',
  'home.syncNow': 'Check for changes',
  'home.automatic': 'Auto-sync is on',
  'home.follow': 'Follows the signed-in account',
  'home.destinationsNext': 'After syncing',
  'home.conflict': 'Recovery blocked',
  'home.checkConflict': 'View recovery details',
  'home.pending': 'pending',
  'settings.sync': 'Accounts and sync',
  'api.review': 'Review API provider',
  'api.grant': 'Trust provider',
  'api.revoke': 'Revoke provider trust',
  'api.manage': 'Manage',
  'api.grantNote': 'Trust this direct connection in the current data folders across OpenAI logins. Session ownership and transfers need separate approval.',
  'api.noSync': 'This will not move sessions or enable auto-sync.',
  'api.revokeNote': 'All ownership and transfer approvals for this configuration will be removed. Auto-sync will pause if this target is in use. Existing sessions will stay in place.',
  'api.revokeOwner': 'Only this ownership and its transfers will be revoked. Manage provider trust separately in Accounts and API providers.',
  'api.stale': 'The provider changed. Refresh and try again.',
  'api.required': 'Review and trust the current direct connection first. This will not sync sessions.',
  'api.trusted': 'API provider trusted',
  'api.revoked': 'Provider trust revoked',
  'api.ownerPending': 'Ownership pending',
  'api.ownerGranted': 'Ownership approved',
  'api.ownerTitle': 'Review session ownership',
  'api.ownerHint': 'Provider trusted. Review session ownership and the archive rule before enabling auto-sync.',
  'api.ownerAction': 'Approve and sync',
  'api.ownerOnly': 'Approve and enable auto-sync',
  'transfer.title': 'Review session transfers',
  'transfer.hint': 'Review new transfers between accounts or workspaces before syncing.',
  'transfer.scope': 'Approval applies only to this target and the directions shown. Reverse transfers and new sources need separate approval.',
  'transfer.partial': 'Incomplete source identity, approve once',
  'transfer.consent': 'I approve the transfers shown above',
  'transfer.action': 'Approve and sync',
  'transfer.review': 'Review the transfers and check the approval box.',
  'api.importFailed': 'Couldn’t save earlier provider approvals',
  'api.importRetry': 'The old records are intact. Check write access to the settings folder and refresh.',
  'owner.review': 'Review session ownership first',
  'owner.note': 'Save the owner and archive rule and pause auto-sync. Transfers require a separate review.',
  'owner.save': 'Approve ownership only',
  'owner.saved': 'Ownership approved. Auto-sync is paused. Review the transfer directions.',
  'transfer.clear': 'Revoke transfers only',
  'transfer.clearNote': 'Keep the target and its ownership. Revoke all transfer directions for this target. If it is in use, auto-sync will pause.',
  'transfer.cleared': 'Transfer approvals revoked',
  'transfer.savedCount': 'Approved directions',
  'catalog.title': 'Accounts and API providers',
  'catalog.accounts': 'Codex accounts',
  'catalog.providers': 'API providers',
  'catalog.choose': 'Choose primary account',
  'catalog.save': 'Set as primary',
  'catalog.setup': 'Pinned archives stay with your primary account. Review the sync target separately.',
  'catalog.subtitle': 'Choosing a primary account won’t switch your login or sync any sessions.',
  'catalog.hint': 'Archived sessions stay with the primary account by default. Only verified Codex identities can be selected.',
  'catalog.change': 'Saving pauses auto-sync. Review session ownership again. API provider trust stays unchanged.',
  'catalog.saved': 'Primary account set. Auto-sync is paused.',
  'catalog.approval': 'Review the sync target and archive rule. Auto-sync starts only after you approve the target.',
  'catalog.direct': 'Check the current direct connection in CC Switch before choosing a primary account.',
  'catalog.verified': 'Trusted',
  'catalog.untrusted': 'Not trusted',
  'catalog.unknown': 'Identity unavailable',
  'catalog.recheck': 'Identity unverified. Check this account in CC Switch and refresh.',
  'catalog.retained': 'Saved primary account. Details currently unavailable.',
  'catalog.empty': 'No Codex accounts found. Sign in through CC Switch and refresh.',
  'catalog.noApi': 'No Codex API providers found.',
  'catalog.unsupported': 'Direct endpoint unavailable',
  'catalog.partial': 'Some entries could not be read. Check the accounts and database in CC Switch.',
  'catalog.info': 'Switch in CC Switch. Provider trust is independent of the login. Ownership depends on the primary account, workspace and archive rule.',
  'catalog.changed': 'Account details changed. Refresh and choose again.',
  'sort.start': 'Reorder',
  'sort.finish': 'Done',
  'sort.move': 'Move',
  'sort.hint': 'Drag the handles or use the up and down arrow keys.',
  'sort.note': 'This only changes the display order. Trust and sync settings stay the same.',
  'sort.changed': 'The list changed. Cancel and start reordering again.',
  'settings.general': 'General',
  'settings.unbound': 'Set your primary account in Overview.',
  'settings.theme': 'Appearance',
  'theme.light': 'Light',
  'theme.dark': 'Dark',
  'diagnostics.checks': 'Connection and account',
  'diagnostics.connection': 'CC Switch settings',
  'diagnostics.direct': 'Direct',
  'diagnostics.mode': 'Connection',
  'diagnostics.repair.hintShort': 'Check for invalid references that can interrupt chats through a relay.',
  'diagnostics.repair.errorDetail': 'Only invalid references (rs_gw_0) in the listed sessions will be repaired. Messages are kept.',
  'diagnostics.provider': 'Provider',
  'history.empty': 'No syncs or repairs with a saved backup.',
  'history.readFailed': 'Can’t read sync history. Check access to the backup folder.',
  'history.note': 'Deleting a backup also removes its sync or repair history entry.',
  'history.title': 'Activity details',
  'history.time': 'Completed',
  'history.today': 'Today',
  'history.yesterday': 'Yesterday',
  'backups.readFailed': 'Can’t read backups. Check access to the Suisei backup folder.',
  'backups.note': 'Backups are stored on this device and may contain private conversations. Keep them private.',
  'backups.storage': 'Local storage',
  'backups.clean': 'Retention period',
  'backups.done': 'Completed backups',
  'backups.recent': 'Showing the 100 most recent backups',
  'history.recent': 'Showing the 100 most recent records',
  'backups.locked': 'An update was interrupted. Review recovery in Overview before deleting backups.',
  'backups.cleanCount': 'Backups to keep',
  'backups.cleanRule': 'Automatic cleanup is off.',
  'backups.reveal': 'Show in File Explorer',
  'backups.revealMac': 'Show in Finder',
  'backups.delete': 'Delete backup',
  'backups.latestProtected': 'The most recent usable backup is always kept.',
  'backups.deleteBusy': 'Try again when the current operation finishes.',
  'preview.auto': 'This will turn on auto-sync.',
  'preview.resume': 'This will resume auto-sync.',
  'preview.target': 'Provider',
  'preview.paused': 'Auto-sync will be paused after this check.',
  'preview.noop': 'No sessions will change now.',
  'preview.repairEmpty': 'No matching records can be repaired in these sessions.',
  'preview.trust': 'Trust and sync',
  'preview.trustOnly': 'Trust and enable auto-sync',
  'preview.files': 'Session files',
  'preview.entries': 'Index entries',
  'preview.apiKeyNote': 'A different API key or endpoint requires new provider and ownership approvals.',
  'preview.allProjectsNote': 'Sync covers unarchived sessions across all projects. Archived sessions follow your archive rule.',
  'nav.settings': 'Settings',
  'nav.diagnostics': 'Diagnostics',
  'nav.refresh': 'Refresh status',
  'nav.close': 'Close',
  'nav.skip': 'Skip to main content',
  'nav.primary': 'Main navigation',
  'browser.offlineTitle': 'Open the desktop app',
  'browser.offlineBody': 'The browser preview can’t access local sessions.',
  'connect.loadingTitle': 'Reading local status',
  'connect.failedTitle': 'Can’t connect to the sync service',
  'connect.failedBody': 'Quit Suisei from the system tray and reopen it.',
  'connect.retry': 'Retry',
  'error.malformed': 'Couldn’t verify the result. Check the current status before trying again.',
  'error.malformedConnect': 'Can’t read the local status. Reopen the app.',
  'error.unknown': 'Couldn’t verify the result. Check Overview first.',
  'status.setup': 'Set a primary account',
  'status.readonly': 'Read-only mode',
  'status.paused': 'Auto-sync paused',
  'status.waiting': 'New target needs approval',
  'status.confirm': 'Review sync target',
  'status.synced': 'Sessions are up to date',
  'status.error': 'Sync needs attention',
  'status.recovery': 'Update interrupted',
  'status.working': 'Syncing sessions',
  'hint.setup': 'Select OpenAI in CC Switch, then sign in to Codex.',
  'hint.readonly': 'Read-only mode blocks syncing, session repairs, recovery and backup deletion.',
  'hint.ready': 'Auto-sync will start shortly.',
  'disk.warning': 'Less than 1 GB free. Free up space and keep backups needed for recovery.',
  'disk.low': 'Not enough disk space. Free up space and review the changes again.',
  'plan.failed': 'Can’t verify session files. Try again after Codex finishes saving.',
  'hint.paused': 'Synced sessions and backups stay on this device.',
  'hint.waiting': 'Sync with this setup starts only after approval.',
  'hint.error': 'Can’t determine sync status. Check your local settings.',
  'hint.recovery': 'Check whether the last update finished.',
  'hint.pausedUntrusted': 'Approving this target will resume auto-sync.',
  'routes.label': 'Session assignments',
  'routes.active': 'Unarchived sessions',
  'routes.archive': 'Archived sessions',
  'routes.endpoint': 'API URL',
  'routes.endpointHidden': 'API URL hidden because it contains sensitive information',
  'routes.endpointRedacted': 'Sensitive path segment hidden',
  'routes.host': 'Host',
  'routes.routeOpenai': 'OpenAI',
  'routes.routeCustom': 'Relay',
  'routes.fixed': 'Keep with primary account',
  'routes.follow': 'Follow unarchived sessions',
  'identity.unknown': 'Not identified',
  'identity.source': 'Account source',
  'identity.current': 'Current OpenAI account',
  'identity.workspace': 'Workspace reference',
  'identity.last': 'Last recognized OpenAI account',
  'identity.lastNote': 'With only an API key, unarchived sessions are assigned to the last recognized OpenAI account.',
  'identity.primary': 'Using the primary account',
  'identity.primaryNote': 'No previous OpenAI account found. Using the primary account.',
  'identity.none': 'No OpenAI account detected',
  'stats.active': 'Unarchived',
  'stats.archived': 'Archived',
  'actions.preview': 'Review sync target',
  'actions.pause': 'Pause auto-sync',
  'actions.resume': 'Resume auto-sync',
  'actions.enableWrites': 'Allow changes…',
  'meta.lastSync': 'Last successful operation',
  'meta.backup': 'Total backup size',
  'meta.free': 'Free space (lowest across drives)',
  'scope.loaded': 'If Codex still shows earlier content, reopen the session.',
  'scope.context': 'When you continue a chat, Codex may still send earlier messages to the relay.',
  'scope.note': 'Suisei updates session assignments locally and doesn’t upload chats. Other accounts on this device may see these sessions.',
  'common.working': 'Working…',
  'common.days': 'days',
  'settings.account.title': 'Primary account and workspace',
  'settings.account.primary': 'Primary account',
  'settings.account.primaryUnknown': 'No primary account',
  'settings.account.login': 'Current OpenAI account',
  'settings.account.loginUnknown': 'No direct OpenAI sign-in detected',
  'settings.account.bind': 'Review account change',
  'settings.account.bindSame': 'This is already your primary account.',
  'settings.account.wait': 'You can change your primary account when sync finishes.',
  'settings.changesBlocked': 'Sync in progress. You can change these settings when it finishes.',
  'settings.account.tip': 'Confirming will change your primary account and turn on auto-sync.',
  'settings.account.local': 'Names and emails from CC Switch are cached only on this device and used if verification fails. Removing the last trusted target for that account and workspace or changing data folders clears the relevant cache in Suisei.',
  'settings.account.bindHint': 'Select OpenAI in CC Switch, then sign in to Codex with the new account.',
  'settings.rule.followTitle': 'Follow unarchived sessions',
  'settings.rule.followDesc': 'Archived sessions switch too. The previous account’s archive may appear empty.',
  'settings.rule.fixedTitle': 'Keep with primary account',
  'settings.rule.fixedDesc': 'Switch back to your primary account to view archived sessions.',
  'settings.paths.title': 'Local data locations',
  'settings.paths.home': 'Codex data folder',
  'settings.paths.cc': 'CC Switch database folder',
  'settings.paths.unknown': 'Not loaded',
  'settings.paths.pick': 'Change folder…',
  'settings.paths.reset': 'Reset both folders',
  'settings.paths.desc': 'If the data location changes, you’ll review it before switching.',
  'settings.paths.review': 'Switch folders and reset settings?',
  'settings.paths.commit': 'Switch folders and reset settings',
  'settings.paths.sqlite': 'Codex index folder',
  'settings.paths.auto': 'Detect automatically',
  'settings.paths.warning': 'Switching folders pauses auto-sync, clears the primary account link, trusted targets and cached profiles, and resets archive and retention rules. Sessions stay in their original folder. Suisei keeps their backups.',
  'preview.editSelection': 'Edit selection',
  'diagnostics.repair.selectionChanged': 'The scan results or sync target changed. Review the selected sessions again.',
  'settings.autostart.title': 'Start at sign-in',
  'settings.language.title': 'Interface language',
  'language.system': 'Match system',
  'language.zh': '简体中文',
  'language.en': 'English',
  'settings.trusts.title': 'Trusted sync targets',
  'settings.trusts.desc': 'Auto-sync applies only to approved ownership and transfer directions.',
  'settings.trusts.scopeDetail': 'Manage ownership and transfer approvals here. Manage provider trust separately in Accounts and API providers.',
  'settings.trusts.empty': 'No trusted sync targets yet.',
  'settings.trusts.revoke': 'Revoke trust',
  'settings.trusts.confirmTitle': 'Revoke trust for this sync target?',
  'settings.trusts.confirmCurrentActive': 'Auto-sync will pause immediately. Synced sessions will remain. You’ll need to approve this target again before syncing to it.',
  'settings.trusts.confirmCurrentPaused': 'Auto-sync will stay paused. Synced sessions will remain. You’ll need to approve this target again.',
  'settings.trusts.confirmOther': 'Synced sessions will remain. You’ll need to approve this target again before syncing to it.',
  'settings.trusts.confirming': 'Revoke trust',
  'settings.trusts.saved': 'Sync target',
  'settings.trusts.current': 'Current',
  'settings.trusts.owner': 'Local sessions assigned to',
  'settings.trusts.missingUrl': 'Full API URL unavailable',
  'settings.trusts.follow': 'Archives follow unarchived sessions',
  'settings.trusts.fixed': 'Archives stay with the primary account',
  'identity.missing': 'Name and email unavailable',
  'diagnostics.recovery.open': 'Review interrupted update',
  'diagnostics.recovery.unavailable': 'No interrupted updates to review.',
  'diagnostics.recovery.conflict': 'Recovery could overwrite newer messages.',
  'diagnostics.retention.offDays': 'No time limit',
  'diagnostics.retention.offCount': 'No count limit',
  'diagnostics.repair.title': 'Session repair',
  'diagnostics.repair.scanFailed': 'Scan incomplete. Close and reopen Session repair.',
  'diagnostics.repair.rescanFailed': 'Rescan failed. Close and reopen Session repair to scan again. You don’t need to repeat the repair.',
  'diagnostics.repair.allSkipped': 'No sessions could be checked.',
  'diagnostics.repair.blockedRecovery': 'Review the interrupted update first.',
  'diagnostics.repair.blockedWorking': 'Wait for sync to finish.',
  'diagnostics.repair.blockedUntrusted': 'Approve the sync target in Overview first.',
  'diagnostics.repair.blockedPrimary': 'Set a primary account in Overview first.',
  'diagnostics.repair.blockedRule': 'Approve the current sync target first.',
  'repair.progress.scan': 'Scanning sessions',
  'repair.progress.counting': 'Counting sessions…',
  'repair.progress.repair': 'Repairing sessions',
  'sync.progress.check': 'Checking sessions',
  'sync.progress.sync': 'Syncing sessions',
  'recovery.none': 'No interrupted write detected',
  'recovery.before': 'The last update wasn’t applied.',
  'recovery.after': 'The last update was fully applied.',
  'recovery.mixed': 'The last update was only partly applied.',
  'recovery.conflict': 'Recovery could overwrite newer messages. A session may be in use, or the files, index and backup may differ.',
  'recoveryAction.before': 'Finish the check without changing any sessions.',
  'recoveryAction.after': 'The completed changes will be kept.',
  'recoveryAction.mixed': 'Only the changes made by that update will be undone.',
  'recoveryAction.conflict': 'Keep the original files and backups. Don’t overwrite sessions manually. If a session is in use, check its status once it’s idle.',
  'preview.title.sync': 'Sync these sessions?',
  'preview.title.syncTrust': 'Allow auto-sync for this target?',
  'preview.title.syncTrustOnly': 'Trust this target and enable auto-sync?',
  'preview.title.syncResume': 'Resume auto-sync?',
  'preview.title.syncNoop': 'No sync needed',
  'preview.title.bind': 'Set this as your primary account?',
  'preview.title.rebind': 'Change your primary account?',
  'preview.title.rule': 'Change the archive rule?',
  'preview.title.repair': 'Repair these sessions?',
  'preview.title.retention': 'Change automatic cleanup settings?',
  'preview.title.retentionOff': 'Turn off automatic cleanup?',
  'preview.title.recovery': 'Review interrupted update',
  'preview.title.recoveryMixed': 'Undo the unfinished update?',
  'preview.title.recoveryConflict': 'Recovery blocked',
  'preview.title.deleteBackup': 'Delete this backup?',
  'preview.close': 'Cancel preview',
  'preview.cancel': 'Cancel',
  'preview.closeOnly': 'Close',
  'preview.confirm.sync': 'Sync sessions',
  'preview.confirm.bind': 'Set account and enable auto-sync',
  'preview.confirm.rebind': 'Change account and enable auto-sync',
  'preview.confirm.rule': 'Apply rule',
  'preview.confirm.ruleEnable': 'Trust and apply rule',
  'preview.confirm.ruleResume': 'Apply and resume auto-sync',
  'preview.confirm.retention': 'Save settings',
  'preview.confirm.recovery': 'Undo last update',
  'preview.confirm.recoveryFinish': 'Finish check',
  'preview.confirm.deleteBackup': 'Delete backup',
  'preview.stale': 'This preview is out of date. Close it and review the changes again.',
  'preview.tokenMissing': 'This preview can’t be confirmed. Review the changes again.',
  'preview.safeNote': 'A local backup is created before sessions are updated.',
  'preview.bindBefore': 'Previous primary',
  'preview.bindAfter': 'New primary',
  'preview.ruleBefore': 'Current rule',
  'preview.ruleAfter': 'New rule',
  'preview.repairNote': 'A local backup is made first. Only invalid references are removed. Messages and session assignments stay the same.',
  'preview.retentionBefore': 'Current settings',
  'preview.retentionAfter': 'New settings',
  'preview.retentionDays': 'Retention period',
  'preview.retentionCount': 'Backups to keep',
  'preview.retentionZero': 'No backups will be deleted now.',
  'preview.retentionNote': 'Matching history entries will also be deleted. This can’t be undone.',
  'preview.backupSize': 'Backup size',
  'preview.deleteBackupScope': 'The matching sync record will also be deleted. Your sessions won’t change.',
  'preview.deleteBackupIrreversible': 'This cannot be undone.',
  'preview.deleteBackupUnavailable': 'Backup not found. Close the preview and check the list again.',
  'dialog.writeTitle': 'Allow ongoing changes to local data?',
  'dialog.writeConfirm': 'Allow changes',
  'dialog.writeBody': 'This preview hasn’t been tested on a physical Mac. It can sync, repair and recover sessions and delete backups. Permission persists after restart. New targets still need approval.',
  'settings.account.bindFirst': 'Review sync settings',
  'setup.bindHint': 'By default, archived sessions stay with this OpenAI account. Unarchived sessions follow the account you switch to.',
  'setup.bindApiKeyHint': 'With API key only, the last recognized OpenAI account is used, or your primary account if none was recorded.',
  'hint.sessionsBusy': 'Some sessions will sync when they’re available.',
  'preview.bindRule': 'Archive rule',
  'preview.refreshing': 'Updating preview…',
  // Errors
  'error.loginMissing': 'No OpenAI sign-in found. Sign in to Codex.',
  'error.loginInvalid': 'Can’t verify local sign-in details. Check your sign-in in Codex.',
  'error.authUntrustedStore': 'This sign-in storage method isn’t supported. This version only reads local sign-in files.',
  'error.authWorkspaceMismatch': 'The sign-in details refer to different workspaces. Check your workspace in Codex.',
  'error.authManagedMarker': 'Can’t verify which OpenAI account CC Switch is using. Select the account again in CC Switch.',
  'error.authLiveMismatch': 'Can’t match the sign-in details in CC Switch and Codex. Check the account in each app.',
  'error.authUnknownMode': 'Unrecognized sign-in method. Check your sign-in settings in Codex.',
  'error.loginUnconfirmed': 'Can’t determine the session account. Check the provider in CC Switch and the account in Codex.',
  'error.providerUnconfirmed': 'Can’t verify the provider. Select a direct provider in CC Switch.',
  'error.providerUnconfirmedBind': 'A direct OpenAI connection is required to set the primary account. Select OpenAI in CC Switch.',
  'error.primaryRequired': 'Set a primary account in Overview first.',
  'error.targetUnconfirmed': 'Review the sync target in Overview first.',
  'error.ccMissing': 'CC Switch data not found. Open CC Switch and select a Codex provider.',
  'error.ccSettings': 'Can’t read CC Switch settings. Open CC Switch and wait for it to finish starting.',
  'error.ccUnifiedHistory': 'Turn off “Unify Codex session history” in CC Switch before syncing.',
  'error.ccConflict': 'CC Switch and Codex settings don’t match yet. Wait for the switch to finish.',
  'error.ccDatabase': 'Can’t read the CC Switch database. Check its folder and keep the database intact.',
  'error.directoryMissing': 'Codex data folder not found. Open Codex once.',
  'error.directoryInvalid': 'Data folder unavailable. Check that it exists and is readable.',
  'error.sqliteInvalid': 'Session index folder unavailable. Check the index folder configured in Codex.',
  'error.codexPathInvalid': 'Choose the Codex folder containing config.toml.',
  'error.ccPathInvalid': 'Choose the CC Switch database folder containing cc-switch.db.',
  'error.directoryConflict': 'CC Switch and CODEX_HOME point to different Codex folders. Check which folder to use.',
  'error.pathRedirected': 'A path redirects elsewhere. Check the actual local folder and keep the original files.',
  'error.configMissing': 'Codex configuration file not found. Select the provider again in CC Switch.',
  'error.configInvalid': 'Can’t read the Codex configuration. Reapply the current settings in CC Switch.',
  'error.configProfile': 'A Codex profile is active. Choose a direct provider without a profile.',
  'error.configRedirect': 'Can’t verify the API URL in use. Check the direct connection settings in CC Switch.',
  'error.providerAuthBinding': 'Can’t verify the linked OpenAI account. Reconnect this account in CC Switch.',
  'error.providerManaged': 'Sync isn’t supported for this provider setup. Choose a direct provider the app can verify.',
  'error.providerMissingCurrent': 'No active provider found. Select a Codex provider in CC Switch.',
  'error.providerMissingEndpoint': 'The relay’s API URL is missing. Check it in CC Switch.',
  'error.providerApiKeyMissing': 'No API key found. Check the selected relay’s key in CC Switch.',
  'error.providerWireApi': 'Unsupported API type. Choose a relay that uses the Responses API.',
  'error.endpointProviderMismatch': 'The API URLs in CC Switch and Codex differ. Reapply the provider settings in CC Switch.',
  'error.providerKindMismatch': 'CC Switch and Codex use different provider types. Check the active provider.',
  'error.providerConfig': 'Can’t verify the provider settings. Check the selected direct provider in CC Switch.',
  'error.endpointLocal': 'This address can’t be used for direct sync. Check the relay’s remote API URL.',
  'error.endpointInvalid': 'Use an HTTP or HTTPS URL without credentials, query parameters or a fragment.',
  'error.routingTakeover': 'CC Switch is proxying Codex. Turn off proxy takeover and switch to a direct connection.',
  'error.routingFailover': 'Can’t verify a direct connection. Select a single direct provider in CC Switch.',
  'error.routingConfigUnreadable': 'Can’t read the proxy settings in CC Switch. Check the database folder.',
  'error.routingStateVersion': 'Unrecognized CC Switch connection format. Check the app versions.',
  'error.routingState': 'Can’t verify how CC Switch connects. Select the Codex provider again in CC Switch.',
  'error.routingRecovery': 'CC Switch needs to recover its connection settings. Complete recovery in CC Switch first.',
  'error.previewExpired': 'The preview expired. Review the changes again.',
  'error.previewChanged': 'The scope changed. Review the session assignments again.',
  'error.targetChanged': 'The sync target changed. Check the new session assignments.',
  'error.tokenInvalid': 'This confirmation is no longer valid. Review the current state again.',
  'error.previewInvalid': 'This confirmation has expired. Review the changes again.',
  'error.paused': 'Auto-sync is paused. Check the target before resuming.',
  'error.readonly': 'Read-only mode is on. Allow changes in Overview first.',
  'error.recoveryNeeded': 'An update was interrupted. Review it in Overview first.',
  'error.recoveryConflict': 'Can’t verify that recovery is safe. Keep the original files and backups and check recovery status.',
  'error.recoveryFailed': 'Couldn’t verify that all changes were undone. Keep your files and backups and check recovery status.',
  'error.recoveryMarkFailed': 'The result couldn’t be recorded. Check recovery status before taking further action.',
  'error.recoveryChanged': 'Recovery status changed. Review the interrupted update again.',
  'error.recoveryMissing': 'This interrupted update is no longer available. Check recovery status again.',
  'error.sessionsBusy': 'Some sessions are in use, so this action didn’t start. Try again when they’re idle.',
  'error.sessionsBusyRepair': 'Selected sessions are in use. Scan again when they’re idle.',
  'error.sessionsBusyRecovery': 'Sessions are in use. Check recovery again when they’re idle.',
  'error.sessionsUnavailable': 'Can’t read the session list or usage status. Check access to the Codex data folder.',
  'error.syncBusy': 'Another operation is in progress. Try again shortly.',
  'error.lockUnavailable': 'Can’t tell whether sessions are in use. Check the data folder and its permissions.',
  'error.sessionMissing': 'Some selected sessions are missing. Reopen Session repair to scan again.',
  'error.noRepairs': 'No matching records in the selected sessions.',
  'error.repairInvalid': 'Can’t verify the selection. Scan again and select the sessions.',
  'error.databaseUnavailable': 'Can’t read the Codex session index. Check access to its folder.',
  'error.indexVerifyFailed': 'Couldn’t verify the session index. Check sync and recovery status before deciding whether to retry.',
  'error.backupCorrupt': 'Backup verification failed. Keep the original files and backups. Don’t overwrite sessions manually.',
  'error.storageUnavailable': 'Can’t read disk information. Check access to the session and backup folders.',
  'error.backupMigration': 'Backups remain in the old folder. Pause sync and quit Suisei. Verify and move the backups before reopening the app.',
  'error.backupUnavailable': 'Can’t use this backup. Keep it and check disk space and folder permissions.',
  'error.cleanupFailed': 'Cleanup didn’t finish. Some backups may have been deleted. Check the list and keep the remaining files.',
  'error.revealFailed': 'Can’t show the backup location. Check the backup list.',
  'error.fileInvalid': 'Can’t verify the session files and index. Keep the original files and check the data folder.',
  'error.fileBusy': 'Sessions are being updated. Try again shortly.',
  'error.fileBusyRetry': 'Sessions are being updated. Auto-sync will try again shortly.',
  'error.commitUncertain': 'Couldn’t verify whether the changes were saved. Check for an interrupted update and keep your sessions and backups.',
  'error.rollbackFailed': 'Couldn’t verify that all changes were undone. Keep your files and backups and check recovery status.',
  'error.writeFailed': 'Couldn’t verify the last update. Check Overview for an interrupted operation before retrying.',
  'error.settingsWriteFailed': 'Settings weren’t saved. Check free space and write access to the app’s data folder.',
  'error.settingsWriteAfterCommit': 'Settings weren’t saved. Sessions may already have changed. Check your sessions and sync status first.',
  'error.recoveryPauseFailed': 'Recovery hasn’t started because the pause setting couldn’t be saved. Check free space and write access to the app’s data folder, then try again.',
  'error.settingsUnreadable': 'Can’t read app settings. Keep the settings file and check its permissions.',
  'error.migrationConflict': 'Both data folders are in use. Preserve both copies and check settings and backups.',
  'error.alreadyRunning': 'Can’t start the sync service. Check whether the app is already running.',
  'error.appDirectoryUnavailable': 'Can’t access the app data folder. Check its permissions.',
  'error.unsupportedAction': 'This version doesn’t support this action.',
  'error.invalidRequest': 'Can’t perform this action. Make your selection again.',
  'error.trustMissing': 'This trust entry is gone. Check the trusted sync targets again.',
  'error.unavailable': 'Sync service unavailable. If it stays offline, reopen the app.',
  'error.autostartFailed': 'Can’t verify the startup setting. Check your system’s startup apps.',
  'error.pickerFailed': 'Can’t open the folder picker. Check file access and try again.',
  'error.invalidPath': 'Can’t use this folder. Choose an accessible local folder.',
  'preview.title.ruleTrust': 'Trust this target and change the archive rule?',
  'preview.trustScope': 'Auto-sync covers only approved owners and transfer directions.',
  'preview.busyOnly': 'These or related sessions are in use. Auto-sync will retry when they’re available.',
  'preview.confirm.recoveryKeep': 'Keep changes and finish',
  'preview.retentionOff': 'Backups will no longer be deleted automatically.',
  'identity.unbound': 'No primary account set',
  'identity.checkAccounts': 'For missing details, check the OpenAI account and workspace in CC Switch.',
  'settings.trusts.more': 'More actions',
  'readonly.archive': 'Archive rules can’t be changed in read-only mode.',
  'readonly.account': 'The primary account can’t be changed in read-only mode.',
  'readonly.repair': 'Sessions can’t be repaired in read-only mode.',
  'readonly.backups': 'Retention rules can’t be changed and backups can’t be deleted in read-only mode.',
  'readonly.delete': 'Backups can’t be deleted in read-only mode.',
  'readonly.enable': 'Allow changes in Overview.',
  'backups.protected': 'Protected',
  'connect.failedMac': 'Quit Suisei from the menu bar and reopen it.',
  'error.routingPending': 'Can’t verify a direct Codex connection yet. Wait for CC Switch to finish switching. If this persists, check proxy takeover.',
  'error.previewRepair': 'This repair preview is out of date. Reopen Session repair to scan again.',
  'error.previewDelete': 'This preview is out of date. Select the backup to delete again.',
  'error.previewRetention': 'The cleanup scope needs approval again. Select the retention rule again.',
  'error.previewRecovery': 'Recovery status changed. Check Overview again.',
  'error.updatedNotSaved': 'Sessions were updated, but sync settings couldn’t be saved. Check your sessions and sync status.',
  'error.repairedNotSaved': 'Sessions were repaired, but the update time wasn’t saved. Scan again without repeating the repair.',
  'error.repairUncertain': 'Settings weren’t saved. Repairs may already be in place. Scan again before retrying.',
  'error.deletedNotSaved': 'Backups and matching history entries were deleted, but the retention rule wasn’t saved. Check the list before trying again.',
  'error.retentionUncertain': 'The retention rule wasn’t saved. Some backups may have been deleted. Check the backup list first.',
  'error.backupProtected': 'This is the most recent usable backup and can’t be deleted.',
  'error.deleteIncomplete': 'Deletion didn’t finish. Check your backup list first.',
}

export const copy = (language: ResolvedLanguage): Translate => key => (language === 'zh' ? zh : en)[key]
export const ruleTitle = (rule: Rule): CopyKey => rule === 'follow' ? 'settings.rule.followTitle' : 'settings.rule.fixedTitle'
export const confirmText = (kind: string): CopyKey => `preview.confirm.${kind}` as CopyKey

export const systemLanguage = (): ResolvedLanguage => {
  const tag = typeof navigator === 'undefined' ? '' : (navigator.languages?.[0] || navigator.language || '')
  return tag.toLowerCase().startsWith('zh') ? 'zh' : 'en'
}
export function languageOf(snapshot: WireSnapshot, system: ResolvedLanguage): ResolvedLanguage {
  return snapshot.language === 'zh' || snapshot.language === 'en' ? snapshot.language : system
}

export function sourceLabel(snapshot: WireSnapshot, t: Translate): string {
  if (snapshot.login || snapshot.source === 'current') return t('identity.current')
  if (!snapshot.primary) return t('identity.unbound')
  switch (snapshot.source) {
    case 'last': return t('identity.last')
    case 'primary': return t('identity.primaryNote')
    default: return t('identity.none')
  }
}

export function routeLabel(route: 'openai' | 'custom' | null, t: Translate): string {
  return route === 'custom' ? t('routes.routeCustom') : route === 'openai' ? t('routes.routeOpenai') : t('identity.unknown')
}

export function providerDisplayName(snapshot: WireSnapshot, t: Translate): string {
  if (snapshot.provider === 'openai') return t('routes.routeOpenai')
  if (snapshot.provider === 'custom') return snapshot.providerName.trim() || t('routes.routeCustom')
  return t('identity.unknown')
}

export function relayWarningText(name: string, language: ResolvedLanguage): string {
  const target = name.trim() || (language === 'zh' ? '中转站' : 'this relay')
  if (language === 'zh') {
    const label = target === '中转站' ? '该中转站' : `「${target}」`
    return `通过${label}续聊时，Codex 可能把之前的消息发给中转站，即使自动同步已暂停。请确认你有权分享。`
  }
  return `When you continue a chat through ${target}, Codex may send earlier messages to the relay even if auto-sync is paused. Only share messages you’re allowed to share.`
}

export function revokeTitleText(name: string, language: ResolvedLanguage): string {
  const clean = name.trim()
  if (!clean) return copy(language)('settings.trusts.confirmTitle')
  return language === 'zh' ? `撤销对「${clean}」的信任？` : `Revoke trust for ${clean}?`
}

export function moreActionsLabel(name: string, language: ResolvedLanguage, detail = ''): string {
  const extra = detail.trim()
  if (extra) {
    return language === 'zh' ? `${name}（${extra}）的更多操作` : `More actions for ${name} (${extra})`
  }
  return language === 'zh' ? `${name} 的更多操作` : `More actions for ${name}`
}

export function endpointLabel(endpoint: string, t: Translate): string {
  return endpoint === '•••' ? t('routes.endpointHidden') : endpoint
}

export function destinations(snapshot: WireSnapshot, t: Translate) {
  const provider = snapshot.provider || null
  const activeId = snapshot.active || (snapshot.source === 'primary' ? snapshot.primary : '')
  const archiveId = snapshot.followArchived ? activeId : snapshot.primary || ''
  const archiveRoute = snapshot.followArchived ? provider : snapshot.provider ? 'openai' : null
  const activeName = providerDisplayName(snapshot, t)
  const distinguish = activeId !== archiveId && workspaceId(activeId) !== workspaceId(archiveId) &&
    accountText(snapshot, activeId, t) === accountText(snapshot, archiveId, t)
  return {
    active: {
      id: activeId,
      workspace: distinguish ? workspaceId(activeId) : '',
      provider,
      route: activeName,
      endpoint: provider === 'custom' ? endpointLabel(snapshot.endpoint, t) : '',
    },
    archive: {
      id: archiveId,
      workspace: distinguish ? workspaceId(archiveId) : '',
      provider: archiveRoute,
      route: archiveRoute === 'openai' ? t('routes.routeOpenai') : archiveRoute === 'custom' ? activeName : t('identity.unknown'),
      pinned: !snapshot.followArchived,
    },
  }
}

/** Resolve a profile only by its opaque identifier; display fields never decide account identity. */
export function profileDisplay(snapshot: WireSnapshot, id: string): { name: string; email: string; text: string } | null {
  const profile = id ? snapshot.profiles.find(item => item.id === id) ??
    snapshot.catalog?.accounts.find(item => item.label === id && item.primary && id === snapshot.primary) : undefined
  if (!profile) return null
  const email = profile.email.trim()
  const name = profile.name.trim() || email
  if (!name && !email) return null
  return { name, email, text: name && email && name !== email ? `${name} · ${email}` : name || email }
}

export function accountText(snapshot: WireSnapshot, id: string, t: Translate, fallback: CopyKey = 'identity.unknown'): string {
  if (!id) return t(fallback)
  return profileDisplay(snapshot, id)?.text ?? t('identity.missing')
}

export function workspaceId(id: string): string {
  return / · ws-([\w-]{6})$/.exec(id)?.[1] ?? ''
}

export function transferCountText(count: number, language: ResolvedLanguage): string {
  const n = numberText(count, language)
  if (language === 'zh') return n + ' 个会话'
  return n + (count === 1 ? ' session' : ' sessions')
}

export function pendingTitleText(count: number, language: ResolvedLanguage): string {
  const formatted = numberText(count, language)
  if (language === 'zh') return `${formatted} 个会话待同步`
  return `${formatted} ${count === 1 ? 'session' : 'sessions'} pending`
}

export function syncTotalText(count: number, language: ResolvedLanguage): string {
  const formatted = numberText(count, language)
  if (language === 'zh') return `待同步 ${formatted} 个会话`
  return `${formatted} ${count === 1 ? 'session' : 'sessions'} to sync`
}

export function deferredTitleText(count: number, language: ResolvedLanguage): string {
  const formatted = numberText(count, language)
  if (language === 'zh') return `${formatted} 个会话等待同步`
  return `${formatted} ${count === 1 ? 'session' : 'sessions'} waiting to sync`
}

export function completedBackupsHeading(count: number, language: ResolvedLanguage): string {
  const formatted = numberText(count, language)
  if (language === 'zh') return `已完成的备份（${formatted} 份）`
  return `Completed backups (${formatted})`
}

export function retentionTitleText(expired: number, days: number, count: number, language: ResolvedLanguage): string {
  if (expired > 0) {
    const formatted = numberText(expired, language)
    return language === 'zh'
      ? `立即删除 ${formatted} 份备份？`
      : `Delete ${formatted} ${expired === 1 ? 'backup' : 'backups'} now?`
  }
  if (days === 0 && count === 0) return copy(language)('preview.title.retentionOff')
  return copy(language)('preview.title.retention')
}

export function retentionConfirmText(expired: number, language: ResolvedLanguage): string {
  if (expired <= 0) return copy(language)('preview.confirm.retention')
  const formatted = numberText(expired, language)
  return language === 'zh'
    ? `保存并删除 ${formatted} 份备份`
    : `Save and delete ${formatted} ${expired === 1 ? 'backup' : 'backups'}`
}

export function retentionDeleteSummaryText(expired: number, language: ResolvedLanguage): string {
  if (expired <= 0) return copy(language)('preview.retentionZero')
  const formatted = numberText(expired, language)
  return language === 'zh'
    ? `将立即删除 ${formatted} 份备份。`
    : `${formatted} ${expired === 1 ? 'backup' : 'backups'} will be deleted now.`
}

export function retentionSaveFailure(deleted: number, language: ResolvedLanguage): string {
  if (!deleted) return copy(language)('error.deletedNotSaved')
  const n = numberText(deleted, language)
  return language === 'zh'
    ? `已删除 ${n} 份备份和对应的同步记录，但保留规则未保存。请先核对备份列表。`
    : `Deleted ${n} ${deleted === 1 ? 'backup' : 'backups'} and matching history entries. The retention rule wasn’t saved. Check the backup list first.`
}

export function retentionRuleSummary(days: number, count: number, language: ResolvedLanguage): string {
  const t = copy(language)
  if (days <= 0 && count <= 0) return t('backups.cleanRule')
  if (language === 'zh') {
    if (days > 0 && count > 0) {
      return `自动清理时，超过 ${days} 天或排在最近 ${count} 份之外的备份将被删除。保留最近一份可用备份和恢复所需的备份。`
    }
    if (days > 0) {
      return `自动删除超过 ${days} 天的备份。保留最近一份可用备份和恢复所需的备份。`
    }
    return `自动删除最近 ${count} 份之外的旧备份。保留最近一份可用备份和恢复所需的备份。`
  }
  if (days > 0 && count > 0) {
    return `Backups older than ${days} days or beyond the latest ${count} are deleted automatically. The latest usable backup and backups needed for recovery are kept.`
  }
  if (days > 0) {
    return `Backups older than ${days} days are deleted automatically. The latest usable backup and backups needed for recovery are kept.`
  }
  return `Older backups beyond the latest ${count} are deleted automatically. The latest usable backup and backups needed for recovery are kept.`
}

export function backupActionLabel(kind: 'reveal' | 'delete', when: string, mac: boolean, language: ResolvedLanguage, blockedReason = ''): string {
  const t = copy(language)
  if (kind === 'reveal') {
    if (language === 'zh') return mac ? `在访达中显示 ${when} 的备份` : `在文件资源管理器中显示 ${when} 的备份`
    return mac ? `Show backup from ${when} in Finder` : `Show backup from ${when} in File Explorer`
  }
  const base = language === 'zh' ? `删除 ${when} 的备份` : `Delete backup from ${when}`
  return blockedReason ? `${base} — ${blockedReason}` : base || t('backups.delete')
}

export function formatNotice(notice: NoticePayload, language: ResolvedLanguage): string {
  const t = copy(language)
  switch (notice.kind) {
    case 'primary':
      return t('catalog.saved')
    case 'sync':
      return t('scope.loaded')
    case 'bind':
      if (notice.rebind) return language === 'zh' ? '已更换主账号。' : 'Primary account changed.'
      return language === 'zh' ? '已绑定主账号。' : 'Primary account set.'
    case 'rule':
      return notice.resumed
        ? (language === 'zh' ? '已应用规则并恢复自动同步。' : 'Rule applied and auto-sync resumed.')
        : (language === 'zh' ? '已应用归档规则。' : 'Archive rule applied.')
    case 'repair':
      return language === 'zh'
        ? '已修复所选会话。请在 Codex 中重新打开这些会话。'
        : 'Repairs complete. Reopen the affected sessions in Codex.'
    case 'retention':
      if (notice.count && notice.count > 0) {
        const formatted = numberText(notice.count, language)
        return language === 'zh'
          ? `已保存设置，并删除 ${formatted} 份备份及对应记录。`
          : `Settings saved. Deleted ${formatted} ${notice.count === 1 ? 'backup' : 'backups'} and matching records.`
      }
      return language === 'zh' ? '已保存备份保留设置。' : 'Backup retention settings saved.'
    case 'recovery':
      if (notice.recoveryKind === 'mixed') {
        return language === 'zh'
          ? '已撤销上次未完成的更新。自动同步仍暂停。'
          : 'Interrupted changes undone. Auto-sync remains paused.'
      }
      if (notice.recoveryKind === 'before') {
        return language === 'zh'
          ? '检查完成，会话未更改。自动同步仍处于暂停状态。'
          : 'Check finished. Sessions were not changed. Auto-sync remains paused.'
      }
      if (notice.recoveryKind === 'after') {
        return language === 'zh'
          ? '检查完成，已保留完成的更改。自动同步仍处于暂停状态。'
          : 'Check finished. Completed changes were kept. Auto-sync remains paused.'
      }
      return language === 'zh'
        ? '检查完成。自动同步仍处于暂停状态。'
        : 'Check finished. Auto-sync remains paused.'
    case 'deleteBackup':
      return language === 'zh'
        ? '已删除备份和对应的同步记录。'
        : 'Backup and matching sync record deleted.'
    case 'paths':
      return notice.reset
        ? (language === 'zh' ? '已切换目录，请重新绑定主账号。' : 'Data folder changed. Set your primary account again.')
        : (language === 'zh' ? '已更改数据目录。' : 'Data folder changed.')
    case 'writes':
      return language === 'zh' ? '已允许修改本机数据。' : 'Local changes are enabled.'
    case 'revoked':
      return notice.current
        ? (language === 'zh' ? '已撤销信任，自动同步已暂停。' : 'Trust revoked. Auto-sync is paused.')
        : (language === 'zh' ? '已撤销信任。' : 'Trust revoked.')
    default:
      return t('nav.close')
  }
}

export function repairHitsText(hits: number, language: ResolvedLanguage): string {
  return language === 'zh' ? `${hits} 处待修复` : `${hits} ${hits === 1 ? 'issue' : 'issues'}`
}

export function repairAllText(count: number, language: ResolvedLanguage, skipped = false): string {
  if (skipped) return language === 'zh' ? `修复列表中全部（${count}）` : `Repair all listed (${count})`
  return language === 'zh' ? `修复全部（${count}）` : `Repair all (${count})`
}

export function repairSelectedText(count: number, language: ResolvedLanguage): string {
  return language === 'zh' ? `修复所选（${count}）` : `Repair selected (${count})`
}

export function repairConfirmButtonText(count: number, language: ResolvedLanguage): string {
  return language === 'zh'
    ? `修复 ${count} 个会话`
    : `Repair ${count} ${count === 1 ? 'session' : 'sessions'}`
}

export function repairSummaryText(count: number, hits: number, language: ResolvedLanguage): string {
  return language === 'zh'
    ? `将修复 ${count} 个会话中的 ${hits} 处无效引用。`
    : `${hits} invalid ${hits === 1 ? 'reference' : 'references'} in ${count} ${count === 1 ? 'session' : 'sessions'} will be repaired.`
}

export function repairProgressText(processed: number, total: number, language: ResolvedLanguage,
  phase: 'scan' | 'check' | 'sync' | 'repair'): string {
  if (language === 'zh') {
    const stage = { scan: '已扫描', check: '已检查', sync: '本次同步', repair: '正在修复' }[phase]
    return `${stage} ${processed} / ${total} 个会话`
  }
  const stage = { scan: 'Scanned', check: 'Checked', sync: 'Syncing', repair: 'Repairing' }[phase]
  return `${stage} ${processed} of ${total} ${total === 1 ? 'session' : 'sessions'}${phase === 'sync' ? ' in this batch' : ''}`
}

export function repairDoneText(sessions: number, records: number, language: ResolvedLanguage): string {
  return language === 'zh'
    ? `已修复 ${sessions} 个会话，共 ${records} 处。请在 Codex 中重新打开这些会话。`
    : `Repaired ${records} ${records === 1 ? 'issue' : 'issues'} in ${sessions} ${sessions === 1 ? 'session' : 'sessions'}. Reopen them in Codex.`
}

export function repairCheckedFoundText(checked: number, found: number, language: ResolvedLanguage): string {
  return language === 'zh'
    ? `已检查 ${checked} 个会话，${found} 个可修复。`
    : `Checked ${checked} ${checked === 1 ? 'session' : 'sessions'}. ${found} ${found === 1 ? 'has' : 'have'} matching issues.`
}

export function repairRescanFoundText(found: number, language: ResolvedLanguage): string {
  return language === 'zh'
    ? `复查发现 ${found} 个会话可修复。`
    : `Rescan found ${found} ${found === 1 ? 'session' : 'sessions'} with matching issues.`
}

export function repairEmptyText(checked: number, language: ResolvedLanguage, partial: boolean): string {
  if (partial) return language === 'zh'
    ? `已检查的 ${checked} 个会话中未发现可修复的无效引用。`
    : `No invalid references found in the ${checked} ${checked === 1 ? 'session' : 'sessions'} checked.`
  return language === 'zh'
    ? `已检查 ${checked} 个会话，未发现可修复的无效引用。`
    : `Checked ${checked} ${checked === 1 ? 'session' : 'sessions'}. No invalid references found.`
}

export function repairSkippedText(busy: number, failed: number, language: ResolvedLanguage): string {
  if (!busy && !failed) return ''
  if (language === 'zh') {
    const parts: string[] = []
    if (busy) parts.push(`${busy} 个使用中的会话`)
    if (failed) parts.push(`${failed} 个无法读取的会话`)
    if (busy && failed) return `跳过 ${parts.join('、')}。请检查读取权限，等会话空闲后重新扫描。`
    const tail = busy
      ? '请在会话空闲后重新扫描。'
      : '请核对数据目录和文件读取权限。'
    return `跳过 ${parts.join('、')}。${tail}`
  }
  const parts: string[] = []
  if (busy) parts.push(`${busy} ${busy === 1 ? 'session' : 'sessions'} in use`)
  if (failed) parts.push(`${failed} unreadable ${failed === 1 ? 'session' : 'sessions'}`)
  if (busy && failed) return `Skipped ${parts.join(' and ')}. Check read access and scan again when sessions are idle.`
  const tail = busy
    ? 'Scan again when the sessions are idle.'
    : 'Check access permissions for the data folder.'
  return `Skipped ${parts.join(' and ')}. ${tail}`
}

export function syncWaitingText(
  threads: number,
  busy: number,
  titles: readonly string[] | undefined,
  language: ResolvedLanguage,
  mode: 'preview' | 'running' | 'waiting',
): string {
  const ready = Math.max(0, threads - busy)
  const names = titles?.filter(Boolean).slice(0, 2) ?? []
  const suffix = names.length ? ` (${names.join(', ')}${names.length < busy ? ', …' : ''})` : ''
  if (language === 'zh') {
    const named = names.length ? `（${names.map(name => `「${name}」`).join('、')}${names.length < busy ? ' 等' : ''}）` : ''
    if (mode === 'preview') {
      return `${ready ? `本次可同步 ${ready} 个，另有` : '本次有'} ${busy} 个会话等待空闲${named}。`
    }
    if (mode === 'running') return `另有 ${busy} 个会话等待空闲${named}。`
    return `${ready ? `本次可同步 ${ready} 个会话。` : ''}会话空闲后会自动重试${named}。`
  }
  const waiting = `${busy} ${busy === 1 ? 'session is' : 'sessions are'} waiting${suffix}.`
  if (mode === 'preview') return `${ready ? `${ready} can sync now. ` : ''}${waiting}`
  if (mode === 'running') return waiting
  return `${ready ? `${ready} can sync now. ` : ''}Auto-sync will retry when the sessions are idle${suffix}.`
}

export function readOnlyHint(action: 'archive' | 'account' | 'repair' | 'backups', snapshot: WireSnapshot, t: Translate): string {
  const hint = t(`readonly.${action}`)
  if (!snapshot.mac) return hint
  return hint + (languageOf(snapshot, systemLanguage()) === 'zh' ? '' : ' ') + t('readonly.enable')
}

export function retentionText(days: number, t: Translate): string {
  return days === 0 ? t('diagnostics.retention.offDays') : `${days} ${t('common.days')}`
}

export function retentionCountText(count: number, language: ResolvedLanguage, t: Translate): string {
  if (count <= 0) return t('diagnostics.retention.offCount')
  return language === 'zh' ? `${count} 份` : `${count} ${count === 1 ? 'backup' : 'backups'}`
}

export function bytesText(bytes: number, language: ResolvedLanguage): string {
  const value = Math.max(0, bytes)
  if (language === 'en' && value === 1) return '1 byte'
  const units = language === 'zh' ? ['B', 'KB', 'MB', 'GB', 'TB'] : ['bytes', 'KB', 'MB', 'GB', 'TB']
  const index = value > 0 ? Math.min(Math.floor(Math.log(value) / Math.log(1024)), units.length - 1) : 0
  const size = value / 1024 ** index
  return `${new Intl.NumberFormat(language === 'zh' ? 'zh-CN' : 'en-US', { maximumFractionDigits: index === 0 ? 0 : 1 }).format(size)} ${units[index]}`
}

export function numberText(value: number, language: ResolvedLanguage): string {
  return new Intl.NumberFormat(language === 'zh' ? 'zh-CN' : 'en-US').format(value)
}

export function dateText(raw: string, language: ResolvedLanguage): string {
  if (!/^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(raw)) return raw
  const normalized = raw.includes(' ') && !raw.includes('T') ? raw.replace(' ', 'T') : raw
  const date = new Date(normalized)
  if (!Number.isFinite(date.getTime())) return raw
  try {
    return new Intl.DateTimeFormat(language === 'zh' ? 'zh-CN' : 'en-US', {
      year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false,
    }).format(date).replace(/[\u200e\u200f\u202a-\u202e]/g, '')
  } catch { return raw }
}

// Match the local times users see, including repeated hours when daylight saving ends.
export function backupRows(entries: readonly BackupEntry[], language: ResolvedLanguage) {
  const locale = language === 'zh' ? 'zh-CN' : 'en-US'
  const time = { hour: '2-digit', minute: '2-digit', hour12: false } as const
  const clock = new Intl.DateTimeFormat(locale, time)
  const full = new Intl.DateTimeFormat(locale, { ...time, year: 'numeric', month: 'short', day: 'numeric' })
  const counts = new Map<string, number>()
  const rows = entries.map(entry => {
    const date = new Date(entry.completed)
    const minute = full.format(date)
    const seconds = ':' + String(date.getSeconds()).padStart(2, '0')
    const fraction = '.' + String(date.getMilliseconds()).padStart(3, '0')
    for (const key of [minute, minute + seconds, minute + seconds + fraction]) {
      counts.set(key, (counts.get(key) ?? 0) + 1)
    }
    return { entry, minute, seconds, fraction }
  })
  // The snapshot is already in stable newest-first order. Number only exact ties.
  const ordinals = new Map<string, number>()
  return rows.map(({ entry, minute, seconds, fraction }) => {
    const exact = minute + seconds + fraction
    let suffix = counts.get(minute + seconds)! > 1 ? fraction : ''
    if (counts.get(exact)! > 1) {
      const n = (ordinals.get(exact) ?? 0) + 1
      ordinals.set(exact, n)
      suffix += language === 'zh' ? ` · 第 ${n} 项` : ` · Item ${n}`
    }
    const precision = counts.get(minute)! > 1 ? seconds + suffix : ''
    return {
      ...entry, clockTime: clock.format(entry.completed) + precision,
      displayTime: minute + precision, detailTime: minute + seconds + suffix,
    }
  })
}

/**
 * Safe service/desktop codes. Unknown strings are never rendered: they may be diagnostic text.
 * Keep environment codes, command rejections, snapshot messages and desktop.rs replies here.
 */
export const backendKeys: Record<string, CopyKey> = {
  'error.auth.missing': 'error.loginMissing',
  'error.auth.invalid': 'error.loginInvalid',
  'error.auth.identity': 'error.loginInvalid',
  'error.auth.conflictingUser': 'error.loginInvalid',
  'error.auth.workspaceMismatch': 'error.authWorkspaceMismatch',
  'error.auth.managedMarker': 'error.authManagedMarker',
  'error.auth.liveMismatch': 'error.authLiveMismatch',
  'error.auth.untrustedStore': 'error.authUntrustedStore',
  'error.auth.unknownMode': 'error.authUnknownMode',
  'error.cc.missing': 'error.ccMissing',
  'error.cc.settingsUnavailable': 'error.ccSettings',
  'error.cc.unifiedHistory': 'error.ccUnifiedHistory',
  'error.cc.pending-write': 'error.ccConflict',
  'error.cc.databaseUnreadable': 'error.ccDatabase',
  'error.provider.switching': 'error.ccConflict',
  'error.directory.missing': 'error.directoryMissing',
  'error.directory.invalid': 'error.directoryInvalid',
  'error.directory.sqliteInvalid': 'error.sqliteInvalid',
  'error.directory.conflict': 'error.directoryConflict',
  'error.config.missing': 'error.configMissing',
  'error.config.invalid': 'error.configInvalid',
  'error.config.profile': 'error.configProfile',
  'error.config.redirect': 'error.configRedirect',
  'error.provider.authBinding': 'error.providerAuthBinding',
  'error.provider.managed': 'error.providerManaged',
  'error.provider.missingEndpoint': 'error.providerMissingEndpoint',
  'error.provider.wireApi': 'error.providerWireApi',
  'error.provider.invalid': 'error.providerConfig',
  'error.provider.apiKeyMissing': 'error.providerApiKeyMissing',
  'error.provider.kindMismatch': 'error.providerKindMismatch',
  'error.provider.missingCurrent': 'error.providerMissingCurrent',
  'error.provider.categoryMismatch': 'error.providerManaged',
  'error.endpoint.providerMismatch': 'error.endpointProviderMismatch',
  'error.endpoint.invalid': 'error.endpointInvalid',
  'error.endpoint.credentials': 'error.endpointInvalid',
  'error.endpoint.fragment': 'error.endpointInvalid',
  'error.endpoint.local': 'error.endpointLocal',
  'error.routing.takeover': 'error.routingTakeover',
  'error.routing.pending': 'error.routingPending',
  'settings_after_sync': 'error.updatedNotSaved',
  'settings_after_repair': 'error.repairedNotSaved',
  'retention_save_after_delete': 'error.deletedNotSaved',
  'backup_protected': 'error.backupProtected',
  'error.routing.failover': 'error.routingFailover',
  'error.routing.configUnreadable': 'error.routingConfigUnreadable',
  'error.routing.stateInvalid': 'error.routingState',
  'error.routing.unknownState': 'error.routingState',
  'error.routing.stateVersion': 'error.routingStateVersion',
  'error.routing.stateRecovery': 'error.routingRecovery',
  'preview_changed': 'error.previewChanged',
  'preview_expired': 'error.previewExpired',
  'target_changed': 'error.targetChanged',
  'token_invalid': 'error.tokenInvalid',
  'preview_missing': 'error.previewInvalid',
  'preview_mismatch': 'error.previewInvalid',
  'token_required': 'error.previewInvalid',
  'paused': 'error.paused',
  'readonly': 'error.readonly',
  'primary_required': 'error.primaryRequired',
  'primary_selected': 'catalog.saved',
  'account_changed': 'catalog.changed',
  'order_changed': 'sort.changed',
  'login_unconfirmed': 'error.loginUnconfirmed',
  'identity_unconfirmed': 'error.loginUnconfirmed',
  'provider_unconfirmed': 'error.providerUnconfirmed',
  'api_trust_required': 'api.required',
  'api_trusted': 'api.trusted',
  'api_revoked': 'api.revoked',
  'ownership_saved': 'owner.saved',
  'ownership_required': 'owner.review',
  'transfers_revoked': 'transfer.cleared',
  'transfer_required': 'transfer.hint',
  'target_unconfirmed': 'error.targetUnconfirmed',
  'recovery_needed': 'error.recoveryNeeded',
  'recovery_required': 'error.recoveryNeeded',
  'recovery_conflict': 'error.recoveryConflict',
  'recovery_failed': 'error.recoveryFailed',
  'recovery_incomplete': 'error.recoveryFailed',
  'recovery_mark_failed': 'error.recoveryMarkFailed',
  'recovery_changed': 'error.recoveryChanged',
  'recovery_missing': 'error.recoveryMissing',
  'recovery_invalid': 'error.recoveryMissing',
  'sessions_busy': 'error.sessionsBusy',
  'sessions_unavailable': 'error.sessionsUnavailable',
  'sync_busy': 'error.syncBusy',
  'lock_unavailable': 'error.lockUnavailable',
  'session_missing': 'error.sessionMissing',
  'no_repairs': 'error.noRepairs',
  'repair_invalid': 'error.repairInvalid',
  'database_unavailable': 'error.databaseUnavailable',
  'index_unavailable': 'error.databaseUnavailable',
  'backup_migration_required': 'error.backupMigration',
  'backup_unavailable': 'error.backupUnavailable',
  'backup_invalid': 'error.backupUnavailable',
  'backup_corrupt': 'error.backupCorrupt',
  'backup_mismatch': 'error.backupCorrupt',
  'backup_unexpected': 'error.backupCorrupt',
  'storage_unavailable': 'error.storageUnavailable',
  'cleanup_failed': 'error.cleanupFailed',
  'reveal_failed': 'error.revealFailed',
  'file_unavailable': 'error.fileInvalid',
  'file_invalid': 'error.fileInvalid',
  'file_changed': 'error.fileBusy',
  'index_conflict': 'error.fileInvalid',
  'index_busy': 'error.fileBusy',
  'index_write_failed': 'error.writeFailed',
  'index_verify_failed': 'error.indexVerifyFailed',
  'plan_stale': 'error.previewChanged',
  'plan_invalid': 'error.writeFailed',
  'plan_failed': 'plan.failed',
  'disk_space_low': 'disk.low',
  'stage_failed': 'error.writeFailed',
  'stage_invalid': 'error.writeFailed',
  'target_write_failed': 'error.writeFailed',
  'verification_failed': 'error.writeFailed',
  'commit_uncertain': 'error.commitUncertain',
  'commit_verification_failed': 'error.commitUncertain',
  'rollback_failed': 'error.rollbackFailed',
  'rollback_deferred': 'error.rollbackFailed',
  'rollback_mark_failed': 'error.rollbackFailed',
  'backup_mark_failed': 'error.recoveryMarkFailed',
  'settings_write_failed': 'error.settingsWriteFailed',
  'settings_invalid': 'error.settingsUnreadable',
  'settings_unreadable': 'error.settingsUnreadable',
  'migration_conflict': 'error.migrationConflict',
  'already_running': 'error.alreadyRunning',
  'app_directory_unavailable': 'error.appDirectoryUnavailable',
  'unsupported_action': 'error.unsupportedAction',
  'invalid_request': 'error.invalidRequest',
  'trust_not_found': 'error.trustMissing',
  'path_redirected': 'error.pathRedirected',
  'path_unavailable': 'error.directoryInvalid',
  'path_invalid': 'error.directoryInvalid',
  'codex_path_invalid': 'error.codexPathInvalid',
  'cc_path_invalid': 'error.ccPathInvalid',
  'path_not_absolute': 'error.directoryInvalid',
  'home_unavailable': 'error.directoryInvalid',
  'sqlite_unavailable': 'error.sqliteInvalid',
  'environment_unavailable': 'error.directoryInvalid',
  'autostart_failed': 'error.autostartFailed',
  'picker_failed': 'error.pickerFailed',
  'invalid_path': 'error.invalidPath',
  'unavailable': 'error.unavailable',
  'operation_failed': 'error.unknown',
}

function backendMessageKey(code: string, context: ErrorContext = 'default'): CopyKey | null {
  if (context === 'bind' && code === 'provider_unconfirmed') return 'error.providerUnconfirmedBind'
  if (['preview_changed', 'preview_expired', 'token_invalid', 'preview_missing', 'preview_mismatch', 'token_required'].includes(code)) {
    if (context === 'repair' || context === 'repairCommit') return 'error.previewRepair'
    if (context === 'retention' || context === 'cleanup') return 'error.previewRetention'
    if (context === 'deleteBackup') return 'error.previewDelete'
    if (context === 'recovery') return 'error.previewRecovery'
  }
  if (context === 'deleteBackup' && code === 'cleanup_failed') return 'error.deleteIncomplete'
  if (context === 'cleanup' && code === 'settings_write_failed') return 'error.retentionUncertain'
  if (context === 'repairCommit' && code === 'settings_write_failed') return 'error.repairUncertain'
  if ((context === 'repair' || context === 'repairCommit') && code === 'sessions_busy') return 'error.sessionsBusyRepair'
  if (context === 'recovery' && code === 'sessions_busy') return 'error.sessionsBusyRecovery'
  if (context === 'recovery' && code === 'settings_write_failed') return 'error.recoveryPauseFailed'
  if (context === 'commit' && code === 'settings_write_failed') return 'error.settingsWriteAfterCommit'
  if (context === 'sync' && (code === 'file_changed' || code === 'index_busy')) return 'error.fileBusyRetry'
  if (context === 'scan' && code === 'plan_failed') return 'diagnostics.repair.scanFailed'
  return Object.prototype.hasOwnProperty.call(backendKeys, code) ? backendKeys[code] : null
}

const informationalMessages = new Set([
  'paused', 'synced', 'refreshed', 'resumed', 'cancelled', 'awaiting_confirmation',
  'repaired', 'recovered', 'writes_enabled', 'retention_updated', 'paths_changed', 'paths_reset', 'revoked', 'backup_deleted',
])

const backupErrorCodes = new Set([
  'backup_migration_required', 'backup_unavailable', 'backup_invalid', 'backup_corrupt', 'backup_mismatch', 'backup_unexpected',
  'storage_unavailable', 'home_unavailable', 'sqlite_unavailable', 'path_redirected',
  'path_not_absolute', 'error.directory.missing', 'error.directory.invalid',
])

export function isBackupErrorCode(code: string): boolean {
  return backupErrorCodes.has(code)
}

/** Translate a snapshot's message; unknown and routine codes fall back to the status hint. */
export function messageText(code: string, t: Translate, opts?: { autoRetry?: boolean }): string {
  if (!code || informationalMessages.has(code)) return ''
  if (code === 'sessions_busy' && opts?.autoRetry) return t('hint.sessionsBusy')
  const key = backendMessageKey(code, opts?.autoRetry ? 'sync' : 'default')
  return key ? t(key) : ''
}

/** Never render an arbitrary Error, diagnostic text or unknown desktop string in the interface. */
export function failureMessage(cause: unknown, language: ResolvedLanguage, context: ErrorContext = 'default'): string {
  const t = copy(language)
  if (typeof cause === 'string') {
    const message = cause.trim()
    const key = backendMessageKey(message, context)
    if (key) return t(key)
  }
  if (cause instanceof Error) {
    if (cause.message === 'MALFORMED') {
      return t(context === 'connect' ? 'error.malformedConnect' : 'error.malformed')
    }
    const key = backendMessageKey(cause.message.trim(), context)
    if (key) return t(key)
  }
  return context === 'connect' ? t('connect.failedBody') : t('error.unknown')
}
