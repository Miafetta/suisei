export type Status = 'setup' | 'readonly' | 'ready' | 'paused' | 'waiting' | 'confirm' | 'synced' | 'error' | 'recovery' | 'working'
export type Language = 'system' | 'zh' | 'en'
export type ResolvedLanguage = 'zh' | 'en'
export type Rule = 'follow' | 'fixed'
export type PreviewKind = 'sync' | 'bind' | 'rule' | 'repair' | 'retention' | 'recovery' | 'deleteBackup' | 'paths'
export type RecoveryKind = 'none' | 'before' | 'after' | 'mixed' | 'conflict'
export type Notice = PreviewKind | 'writes' | 'revoked' | 'primary'
export type ViewMode = 'connecting' | 'offline' | 'failed' | 'ready'
export type RetentionValue = 0 | 7 | 30 | 90
export const retentionCounts = [0, 1, 3, 5, 10, 20, 50, 100]
export type ControlAction = 'status' | 'refresh' | 'pause' | 'resume' | 'preview' | 'previewBind' |
  'previewRule' | 'confirm' | 'cancel' | 'sessions' | 'cancelScan' | 'previewRepair' | 'repair' | 'revoke' | 'recover' |
  'previewRetention' | 'previewRetentionCount' | 'retention' | 'previewDeleteBackup' | 'deleteBackup' | 'revealBackup' |
  'language' | 'enableWrites' | 'autostart' | 'pickHome' | 'pickCc' | 'resetPaths' | 'confirmPaths' |
  'selectPrimary' | 'orderTrusts' | 'trustProvider' | 'revokeProvider' | 'confirmTransfer' | 'approveOwnership' | 'revokeTransfers'

export interface AccountChoice {
  key: string
  label: string
  name: string
  email: string
  current: boolean
  primary: boolean
  trusted: boolean
  selectable: boolean
}
export interface ApiChoice {
  key: string
  name: string
  endpoint: string
  current: boolean
  trusted: boolean
  available: boolean
  authorized?: boolean
}

export interface TransferReview {
  from: string
  to: string
  count: number
  reusable: boolean
}
export interface Catalog {
  accounts: AccountChoice[]
  providers: ApiChoice[]
  incomplete: boolean
  migrationFailed?: boolean
}

export interface SessionEntry {
  id: string
  title: string
}

export interface TrustEntry extends SessionEntry {
  transferCount?: number
  provider?: '' | 'openai' | 'custom'
  providerName?: string
  endpoint?: string
  host?: string
  primary?: string
  active?: string
  rule?: '' | 'fixed' | 'follow'
  current?: boolean
}

export interface RepairSession extends SessionEntry {
  project?: string
  updatedAt?: number
  archived?: boolean
  hits: number
}

export interface Profile {
  id: string
  name: string
  email: string
}

export interface BackupEntry {
  id: string
  completed: number
  files: number
  rows: number
  bytes: number
}

export interface BackupSummary {
  completedCount: number
  entries: BackupEntry[]
  bytes: number
  free: number
  expired: number
  recovery: RecoveryKind
  token: string
  error?: string
  deleted?: number
}

export interface NoticePayload {
  kind: Notice
  count?: number
  current?: boolean
  rebind?: boolean
  resumed?: boolean
  recoveryKind?: RecoveryKind
  reset?: boolean
}

/** Exact wire shape of `control` results and `snapshot` event payloads. */
export interface WireSnapshot {
  status: Status
  message: string
  language: Language
  mac: boolean
  writable: boolean
  paused: boolean
  autostart: boolean
  home: string
  cc: string
  pathChange?: { home: string; cc: string; previousSqlite: string; sqlite: string }
  primary: string
  login: string
  active: string
  profiles: Profile[]
  catalog?: Catalog
  provider: '' | 'openai' | 'custom'
  providerName: string
  endpoint: string
  source: '' | 'current' | 'last' | 'primary'
  followArchived: boolean
  trusted: boolean
  providerTrusted?: boolean
  transfers?: TransferReview[]
  currentTrust: string
  threads: number
  archives: number
  files: number
  rows: number
  busy: number
  busyTitles?: string[]
  repairs: number
  scanChecked: number
  scanBusy: number
  scanFailed: number
  lastSync: string
  token: string
  retention: number
  retentionCount: number
  backup: BackupSummary
  sessions: RepairSession[]
  trusts: TrustEntry[]
}

/** An explicit, read-only preview. `verified` is the snapshot that the token was issued against. */
export interface Preview {
  kind: PreviewKind
  arg: string
  repairIds?: string[]
  token: string
  busy: boolean
  before: WireSnapshot
  verified: WireSnapshot
}

export interface RepairProgress {
  phase: 'scan' | 'repair'
  processed: number
  total: number
}

export interface SyncProgress {
  phase: 'check' | 'sync'
  processed: number
  total: number
}

export interface View {
  state: WireSnapshot
  preview: Preview | null
  repairProgress: RepairProgress | null
  syncProgress: SyncProgress | null
  previewBusy: boolean
  busy: string
  confirming: boolean
  cancelling: boolean
  error: string
  notice: NoticePayload | null
  mode: ViewMode
  connectionError: string
}

export const emptySnapshot: WireSnapshot = {
  status: 'setup', message: '', language: 'system', mac: false,
  writable: false, paused: false, autostart: false, home: '', cc: '',
  primary: '', login: '', active: '', profiles: [], provider: '', providerName: '', endpoint: '', source: '',
  followArchived: false, trusted: false, currentTrust: '', threads: 0, archives: 0, files: 0,
  rows: 0, busy: 0, repairs: 0, scanChecked: 0, scanBusy: 0, scanFailed: 0, lastSync: '', token: '', retention: 0, retentionCount: 0,
  backup: { completedCount: 0, entries: [], bytes: 0, free: 0, expired: 0, recovery: 'none', token: '' },
  sessions: [], trusts: [],
}

const statuses: readonly Status[] = ['setup', 'readonly', 'ready', 'paused', 'waiting', 'confirm', 'synced', 'error', 'recovery', 'working']
const languages: readonly Language[] = ['system', 'zh', 'en']
const sources = ['', 'current', 'last', 'primary'] as const
const providers = ['', 'openai', 'custom'] as const
const trustRules = ['', 'fixed', 'follow'] as const
const recoveries: readonly RecoveryKind[] = ['none', 'before', 'after', 'mixed', 'conflict']

const isRecord = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value)
const isText = (value: unknown): value is string => typeof value === 'string'
const isFlag = (value: unknown): value is boolean => typeof value === 'boolean'
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
export const isProgressCounts = (value: unknown): value is [number, number] =>
  Array.isArray(value) && value.length === 2 && isCount(value[0]) && isCount(value[1]) && value[0] <= value[1]
const isOneOf = <T extends string>(list: readonly T[], value: unknown): value is T =>
  typeof value === 'string' && list.includes(value as T)
const isSessionList = (value: unknown): value is SessionEntry[] =>
  Array.isArray(value) && value.every(item => isRecord(item) && isText(item.id) && isText(item.title))
const isTrustList = (value: unknown): value is TrustEntry[] =>
  Array.isArray(value) && value.every(item =>
    isRecord(item) && isText(item.id) && isText(item.title) &&
    (item.transferCount === undefined || isCount(item.transferCount)) &&
    (item.provider === undefined || isOneOf(providers, item.provider)) &&
    (item.providerName === undefined || isText(item.providerName)) &&
    (item.endpoint === undefined || isText(item.endpoint)) &&
    (item.host === undefined || isText(item.host)) &&
    (item.primary === undefined || isText(item.primary)) &&
    (item.active === undefined || isText(item.active)) &&
    (item.rule === undefined || isOneOf(trustRules, item.rule)) &&
    (item.current === undefined || isFlag(item.current)))
const isRepairList = (value: unknown): value is RepairSession[] =>
  isSessionList(value) && value.every(item => isRecord(item) && item.id.length > 0 &&
    isCount(item.hits) && item.hits > 0 &&
    (item.project === undefined || isText(item.project)) &&
    (item.archived === undefined || isFlag(item.archived)) &&
    (item.updatedAt === undefined || (isCount(item.updatedAt) && item.updatedAt <= 8_640_000_000_000_000)))
const isProfileList = (value: unknown, ids: readonly string[]): value is Profile[] =>
  Array.isArray(value) &&
  value.every(item => isRecord(item) && isText(item.id) && isText(item.name) && isText(item.email) && ids.includes(item.id))

function isCatalog(value: unknown): value is Catalog {
  if (!isRecord(value) || !isFlag(value.incomplete) || !Array.isArray(value.accounts) || !Array.isArray(value.providers)) return false
  if (value.migrationFailed !== undefined && !isFlag(value.migrationFailed)) return false
  const seen = new Set<string>()
  const valid = (row: unknown): row is Record<string, unknown> => {
    if (!isRecord(row) || !isText(row.key) || !/^[a-zA-Z0-9_-]{43}$/.test(row.key) || seen.has(row.key)) return false
    seen.add(row.key)
    return isText(row.name) && isFlag(row.current) && isFlag(row.trusted)
  }
  return value.accounts.every(row => valid(row) && isText(row.label) && isText(row.email) &&
    isFlag(row.primary) && isFlag(row.selectable) && (!row.selectable || Boolean(row.label))) &&
    value.providers.every(row => valid(row) && isText(row.endpoint) && isFlag(row.available) &&
      (row.authorized === undefined || (isFlag(row.authorized) && (!row.authorized || row.trusted)))) &&
    value.accounts.filter(row => row.primary).length <= 1 &&
    [...value.accounts, ...value.providers].filter(row => row.current).length <= 1
}

/** TypeScript types disappear at runtime: validate both cached results and pushed events. */
export function isSnapshot(value: unknown): value is WireSnapshot {
  if (!isRecord(value) || !isRecord(value.backup) || !isTrustList(value.trusts)) return false
  if (value.catalog !== undefined && !isCatalog(value.catalog)) return false
  const b = value.backup
  const paths = value.pathChange
  if (paths !== undefined && (!isRecord(paths) || !isText(paths.home) || !isText(paths.cc) ||
      !isText(paths.previousSqlite) || !isText(paths.sqlite) || !isText(value.token) || !value.token.trim())) return false
  if (value.providerTrusted !== undefined && !isFlag(value.providerTrusted)) return false
  if (value.transfers !== undefined && (!Array.isArray(value.transfers) || !value.transfers.every(pair =>
    isRecord(pair) && isText(pair.from) && isText(pair.to) && pair.to && isCount(pair.count) && pair.count > 0 &&
    isFlag(pair.reusable) && (!pair.reusable || pair.from)))) return false
  const profileIds = [
    ...(value.transfers ?? []).flatMap((pair: TransferReview) => [pair.from, pair.to]),
    value.primary, value.login, value.active,
    ...value.trusts.flatMap(item => [item.primary, item.active]),
  ].filter((id): id is string => isText(id) && id.length > 0)
  return isOneOf(statuses, value.status) && isText(value.message) && isOneOf(languages, value.language) &&
    isFlag(value.mac) && isFlag(value.writable) && isFlag(value.paused) && isFlag(value.autostart) &&
    isText(value.home) && isText(value.cc) && isText(value.primary) && isText(value.login) &&
    isText(value.active) &&
    isProfileList(value.profiles, profileIds) &&
    isOneOf(providers, value.provider) && isText(value.providerName) && isText(value.endpoint) &&
    isOneOf(sources, value.source) && isFlag(value.followArchived) && isFlag(value.trusted) && isText(value.currentTrust) &&
    [value.threads, value.archives, value.files, value.rows, value.busy, value.repairs, value.retention,
      value.scanBusy, value.scanFailed,
      b.bytes, b.free, b.expired].every(isCount) &&
    (value.busyTitles === undefined || (Array.isArray(value.busyTitles) && value.busyTitles.length <= 2 && value.busyTitles.every(isText))) &&
    isCount(value.retentionCount) && retentionCounts.includes(value.retentionCount) &&
    isCount(b.completedCount) && Array.isArray(b.entries) && b.entries.length === Math.min(b.completedCount, 100) &&
    b.entries.every(entry => isRecord(entry) && isText(entry.id) && /^[a-f0-9]{32}$/.test(entry.id) &&
      isCount(entry.completed) && entry.completed <= 8_640_000_000_000_000 &&
      isCount(entry.files) && isCount(entry.rows) && isCount(entry.bytes)) &&
    new Set(b.entries.map(entry => entry.id)).size === b.entries.length &&
    isText(value.lastSync) && isText(value.token) && isOneOf(recoveries, b.recovery) && isText(b.token) &&
    (b.error === undefined || isText(b.error)) && (b.deleted === undefined || isCount(b.deleted)) &&
    isRepairList(value.sessions) && isCount(value.scanChecked) && value.sessions.length <= value.scanChecked &&
    new Set(value.sessions.map(item => item.id)).size === value.sessions.length
}
