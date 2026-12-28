import type {
  ControlAction, Language, NoticePayload, Preview, PreviewKind, RecoveryKind, ResolvedLanguage, RetentionValue, Rule, View, ViewMode, WireSnapshot,
} from './contract'
import { isProgressCounts, isSnapshot, retentionCounts } from './contract'
import { copy, failureMessage, languageOf, messageText, retentionSaveFailure, systemLanguage, type ErrorContext } from './copy'

/** The production adapter is Tauri invoke; synthetic tests inject the same send-shaped fake. */
export interface Desktop {
  send(action: ControlAction, value: string, onProgress?: (counts: unknown) => void): Promise<unknown>
}

export function createView(snapshot: WireSnapshot, mode: ViewMode): View {
  return {
    state: snapshot, preview: null, previewBusy: false, busy: '', confirming: false,
    cancelling: false, error: '', notice: null, repairProgress: null, syncProgress: null,
    mode, connectionError: '',
  }
}

const clone = (snapshot: WireSnapshot): WireSnapshot => ({ ...snapshot, backup: { ...snapshot.backup } })
const validToken = (token: string): boolean => token.trim().length > 0
const recoveryValue = (value: RecoveryKind): boolean => value === 'before' || value === 'after' || value === 'mixed'

/** Target, rule, permissions and scope only. Backup bytes, free space and expiry change on every poll. */
function fingerprint(snapshot: WireSnapshot): string {
  return JSON.stringify([
    snapshot.status, snapshot.home, snapshot.cc, snapshot.primary, snapshot.login, snapshot.active,
    snapshot.provider, snapshot.endpoint, snapshot.source, snapshot.followArchived, snapshot.writable,
    snapshot.providerTrusted, snapshot.transfers, snapshot.currentTrust,
    snapshot.trusted, snapshot.paused, snapshot.threads, snapshot.archives, snapshot.files, snapshot.rows,
    snapshot.busy, snapshot.repairs, snapshot.retention, snapshot.retentionCount, snapshot.token,
    snapshot.backup.recovery, snapshot.backup.token,
    snapshot.pathChange,
  ])
}

export function previewCurrent(preview: Preview, state: WireSnapshot): boolean {
  if (preview.kind === 'retention' && preview.verified.backup.expired !== state.backup.expired) return false
  if (preview.kind === 'deleteBackup') {
    const selected = state.backup.entries.slice(1).find(entry => entry.id === preview.arg)
    const shown = preview.before.backup.entries.find(entry => entry.id === preview.arg)
    if (!selected || !shown || selected.completed !== shown.completed || selected.files !== shown.files ||
        selected.bytes !== shown.bytes || selected.rows !== shown.rows) return false
  }
  return fingerprint(preview.verified) === fingerprint(state)
}

/** One read-only preview and one explicit confirmation at a time. No optimistic state is applied. */
export class Session {
  private scanCancelled = false
  constructor(public readonly view: View, private readonly desktop: Desktop) {}

  private languageCode(): ResolvedLanguage {
    return languageOf(this.view.state, systemLanguage())
  }

  idle(allowWorking = false): boolean {
    const v = this.view
    return v.mode === 'ready' && (allowWorking || v.state.status !== 'working') &&
      !v.busy && !v.confirming && !v.cancelling && !v.previewBusy
  }

  private async send(action: ControlAction, value: string): Promise<unknown> {
    const phase = action === 'sessions' ? 'scan' : action === 'repair' ? 'repair' :
      action === 'confirm' || action === 'confirmTransfer' ? 'sync' : ['preview', 'previewRule', 'previewBind'].includes(action) ? 'check' : null
    if (!phase) return this.desktop.send(action, value)
    const v = this.view
    if (phase === 'repair') v.repairProgress = { phase, processed: 0, total: v.state.threads }
    if (phase === 'sync' && v.state.threads > v.state.busy) {
      v.syncProgress = { phase, processed: 0, total: v.state.threads - v.state.busy }
    }
    let active = true
    try {
      return await this.desktop.send(action, value, counts => {
        if (!active || (phase === 'scan' && this.scanCancelled) || !isProgressCounts(counts)) return
        const [processed, total] = counts
        const sync = phase === 'sync' || phase === 'check'
        const last = sync ? v.syncProgress : v.repairProgress
        if (last && (total !== last.total || processed <= last.processed)) return
        if (sync) v.syncProgress = { phase, processed, total }
        else v.repairProgress = { phase, processed, total }
      })
    } finally {
      active = false
    }
  }

  private fail(cause: unknown, context: ErrorContext = 'default') {
    const code = this.languageCode()
    const v = this.view
    if (typeof cause === 'string' && (cause.startsWith('error.') || cause === 'target_changed') &&
      !v.preview && v.state.backup.recovery === 'none') {
      // The worker's error snapshot can arrive while its command is still pending.
      v.state = {
        ...v.state, status: 'error', message: cause, provider: '', providerName: '', active: '', login: '',
        endpoint: '', providerTrusted: false, transfers: [], trusted: false, currentTrust: '', source: '', profiles: [], busyTitles: [],
        threads: 0, archives: 0, rows: 0, files: 0, busy: 0, token: '',
      }
    }
    this.view.error = cause instanceof Error && cause.message === 'TOKEN_MISSING'
      ? copy(code)('preview.tokenMissing') : failureMessage(cause, code, context)
  }

  /** Adopt a tray/background snapshot only when no request or confirmation is in flight. */
  accept(snapshot: WireSnapshot) {
    const v = this.view
    if (v.mode !== 'connecting' && !this.idle(true)) return
    if (v.state.status === 'error' && v.error === messageText(v.state.message, copy(this.languageCode()))) v.error = ''
    const total = snapshot.threads - snapshot.busy
    v.syncProgress = snapshot.status === 'working' && !snapshot.repairs && total > 0
      ? { phase: 'sync', processed: 0, total } : null
    v.state = snapshot
  }

  acceptSyncProgress(counts: unknown) {
    const v = this.view
    const current = v.syncProgress
    if (v.state.status !== 'working' || v.busy || current?.phase !== 'sync' || !isProgressCounts(counts)) return
    if (counts[1] === current.total && counts[0] > current.processed) current.processed = counts[0]
  }

  private discardPreview() {
    const v = this.view
    // Never expose a proposed setting as committed while cancellation is in flight.
    if (v.preview && previewCurrent(v.preview, v.state)) v.state = v.preview.before
    v.preview = null
  }

  private async providePreview(kind: PreviewKind, action: ControlAction, input: string | string[], replaceExisting = false): Promise<boolean> {
    const v = this.view
    const previous = v.preview
    if (!this.idle() || (previous && !(replaceExisting && previous.kind === kind))) return false
    const samePreview = previous?.kind === kind
    const before = samePreview && previous ? previous.before : clone(v.state)
    const arg = typeof input === 'string' ? input : JSON.stringify(input)
    const repairIds = Array.isArray(input) ? input : undefined
    v.busy = action
    v.previewBusy = true
    v.error = ''
    v.notice = null
    try {
      const result = await this.send(action, action === 'previewRetentionCount' ? arg.slice(6) : arg)
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      if (v.busy !== action) return false
      if (!validToken(result.token)) throw new Error('TOKEN_MISSING')
      if (repairIds && result.repairs > 0) {
        const selected = new Set(repairIds)
        const hits = before.sessions.reduce((sum, item) => sum + (selected.has(item.id) ? item.hits : 0), 0)
        if (result.threads !== selected.size || result.repairs !== hits || result.rows || result.busy) {
          await this.desktop.send('cancel', '')
          this.fail('preview_changed', 'repair')
          return false
        }
      }
      v.preview = { kind, arg, repairIds, token: result.token, busy: false, before, verified: clone(result) }
      v.state = result
      return true
    } catch (cause) {
      if (replaceExisting && v.preview?.kind === kind) this.discardPreview()
      const ctx: ErrorContext = kind === 'sync' || kind === 'rule' || kind === 'paths' ? 'default' : kind
      this.fail(cause, ctx)
      return false
    } finally {
      if (v.busy === action) v.busy = ''
      v.syncProgress = null
      v.previewBusy = false
    }
  }

  previewSync() { return this.providePreview('sync', 'preview', '') }
  previewFirstRule(rule: Rule) {
    const v = this.view
    if (v.preview?.kind !== 'sync' || v.preview.before.trusts.length || !v.preview.before.primary ||
      (rule !== 'follow' && rule !== 'fixed')) return Promise.resolve(false)
    return this.providePreview('sync', 'previewRule', rule, true)
  }
  previewBind(rule: Rule | '' = '') {
    if (rule !== '' && rule !== 'follow' && rule !== 'fixed') return Promise.resolve(false)
    if (!this.view.state.login.trim()) return Promise.resolve(false)
    // Switching the rule keeps the original "before" snapshot and requests a fresh token.
    const switchingRule = this.view.preview?.kind === 'bind' && this.view.preview.arg !== rule
    return this.providePreview('bind', 'previewBind', rule, switchingRule)
  }
  previewRule(rule: Rule) {
    if (rule !== 'follow' && rule !== 'fixed') return Promise.resolve(false)
    return this.providePreview('rule', 'previewRule', rule)
  }
  previewRepair(ids: string[]) {
    const selected = new Set(ids)
    if (!selected.size || selected.size !== ids.length) return Promise.resolve(false)
    const matches = this.view.state.sessions.filter(item => selected.has(item.id) && item.hits > 0)
    if (matches.length !== selected.size) return Promise.resolve(false)
    return this.providePreview('repair', 'previewRepair', matches.map(item => item.id))
  }
  previewRetention(days: RetentionValue) {
    if (days !== 0 && days !== 7 && days !== 30 && days !== 90) return Promise.resolve(false)
    return this.providePreview('retention', 'previewRetention', String(days))
  }
  previewRetentionCount(count: number) {
    if (!retentionCounts.includes(count)) return Promise.resolve(false)
    return this.providePreview('retention', 'previewRetentionCount', 'count:' + count)
  }
  previewDeleteBackup(id: string) {
    const s = this.view.state
    if (!s.writable || s.backup.recovery !== 'none' || Boolean(s.backup.error) ||
      s.backup.entries.findIndex(item => item.id === id) <= 0) {
      return Promise.resolve(false)
    }
    return this.providePreview('deleteBackup', 'previewDeleteBackup', id)
  }
  revealBackup(id: string) {
    if (!this.view.state.backup.entries.some(item => item.id === id)) return Promise.resolve(false)
    return this.run('revealBackup', id)
  }

  /** Recovery has no separate preview command; show the already-read snapshot for explicit decision. */
  openRecovery(): boolean {
    const v = this.view
    if (!this.idle() || v.preview) return false
    if (v.state.backup.recovery === 'none') {
      v.error = copy(this.languageCode())('diagnostics.recovery.unavailable')
      return false
    }
    v.error = ''
    v.notice = null
    v.preview = {
      kind: 'recovery', arg: v.state.backup.recovery, token: v.state.backup.token, busy: false,
      before: clone(v.state), verified: clone(v.state),
    }
    return true
  }

  private buildConfirmNotice(p: Preview, result: WireSnapshot): NoticePayload | null {
    switch (p.kind) {
      case 'sync':
        return !p.verified.trusted && p.verified.threads > p.verified.busy && result.status === 'synced'
          ? { kind: 'sync' } : null
      case 'rule':
        return p.before.paused && !result.paused ? { kind: 'rule', resumed: true } : null
      case 'bind':
        return { kind: 'bind', rebind: Boolean(p.before.primary) }
      case 'repair':
        return { kind: 'repair', count: p.verified.threads }
      case 'retention': {
        const deleted = typeof result.backup.deleted === 'number'
          ? result.backup.deleted
          : p.verified.backup.expired
        return { kind: 'retention', count: deleted }
      }
      case 'recovery':
        return { kind: 'recovery', recoveryKind: p.before.backup.recovery }
      case 'deleteBackup':
        return { kind: 'deleteBackup' }
      case 'paths':
        return { kind: 'paths', reset: true }
    }
  }

  async confirm(decision: 'sync' | 'ownership' | 'transfer' = 'sync'): Promise<boolean> {
    const v = this.view
    const p = v.preview
    if (!this.idle() || !p || !validToken(p.token) || !previewCurrent(p, v.state)) return false
    if (p.kind === 'paths' ? !p.verified.pathChange : !v.state.writable) return false
    if (p.kind === 'repair' && (!p.verified.repairs || !p.repairIds?.length)) return false
    if (p.kind === 'recovery' && (p.arg !== v.state.backup.recovery || !recoveryValue(v.state.backup.recovery))) return false
    if (p.kind === 'retention' && !['0', '7', '30', '90'].includes(p.arg) &&
      !retentionCounts.some(n => p.arg === 'count:' + n)) return false
    if (p.kind === 'deleteBackup' && v.state.backup.entries.findIndex(item => item.id === p.arg) <= 0) return false
    const sync = ['sync', 'bind', 'rule'].includes(p.kind)
    if (sync && p.verified.provider === 'custom' && p.verified.providerTrusted === false) return false
    const required = sync && p.verified.transfers?.length ? (p.verified.currentTrust ? 'transfer' : 'ownership') : 'sync'
    if (decision !== required) return false
    const approval = decision === 'ownership' ? 'approveOwnership' : decision === 'transfer' ? 'confirmTransfer' : 'confirm'
    const action = {
      sync: approval, bind: approval, rule: approval, repair: 'repair',
      retention: 'retention', recovery: 'recover', deleteBackup: 'deleteBackup', paths: 'confirmPaths',
    } as const
    p.busy = true
    v.busy = p.kind
    v.confirming = true
    v.error = ''
    v.notice = null
    try {
      const result = await this.send(action[p.kind], p.token)
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      v.state = result
      v.preview = null
      v.notice = decision === 'ownership' ? null : this.buildConfirmNotice(p, result)
      return true
    } catch (cause) {
      this.discardPreview()
      // A rejected token can never be retried. Best-effort cancel must not mask the real failure.
      v.busy = 'cancel'
      v.cancelling = true
      try {
        const cancelled = await this.desktop.send('cancel', '')
        if (isSnapshot(cancelled)) v.state = cancelled
      } catch { /* Token is already discarded locally. */ }
      finally { v.cancelling = false; v.busy = '' }
      // Only this result proves that cleanup removed the entire revalidated preview set.
      if (p.kind === 'retention' && cause === 'retention_save_after_delete') {
        v.error = retentionSaveFailure(p.verified.backup.expired, this.languageCode())
        return false
      }
      let ctx: ErrorContext = 'default'
      if (p.kind === 'repair') ctx = 'repairCommit'
      else if (p.kind === 'retention') ctx = p.verified.backup.expired ? 'cleanup' : 'retention'
      else if (p.kind === 'recovery' || p.kind === 'deleteBackup') ctx = p.kind
      else if (p.kind === 'bind' && cause === 'provider_unconfirmed') ctx = 'bind'
      else if (p.kind !== 'paths' && (p.verified.threads > p.verified.busy || p.verified.files || p.verified.rows)) ctx = 'commit'
      this.fail(cause, ctx)
      return false
    } finally {
      p.busy = false
      v.repairProgress = null
      v.syncProgress = null
      v.confirming = false
      if (v.busy === p.kind) v.busy = ''
      v.previewBusy = false
    }
  }

  async cancel(): Promise<boolean> {
    const v = this.view
    if (!this.idle(true) || !v.preview) return false
    // An expired preview can outlive its token while a new automatic sync starts.
    if (v.state.status === 'working') {
      if (previewCurrent(v.preview, v.state)) return false
      this.discardPreview()
      return true
    }
    this.discardPreview()
    v.busy = 'cancel'
    v.cancelling = true
    v.error = ''
    v.notice = null
    try {
      const result = await this.desktop.send('cancel', '')
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      v.state = result
      return true
    } catch (cause) {
      this.fail(cause)
      return false
    } finally {
      v.cancelling = false
      v.busy = ''
      v.previewBusy = false
    }
  }

  async refresh(): Promise<boolean> {
    const v = this.view
    if (!this.idle() || v.preview) return false
    v.busy = 'refresh'
    v.error = ''
    v.notice = null
    try {
      const result = await this.desktop.send('refresh', '')
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      v.state = result
      return true
    } catch (cause) {
      this.fail(cause)
      return false
    } finally { v.busy = '' }
  }

  private async run(action: ControlAction, value: string, notice: NoticePayload | null = null, context: ErrorContext = 'default'): Promise<boolean> {
    const v = this.view
    if (!this.idle() || v.preview) return false
    if (action === 'sessions') this.scanCancelled = false
    v.busy = action
    v.error = ''
    v.notice = null
    try {
      const result = await this.send(action, value)
      if (action === 'sessions' && this.scanCancelled) return false
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      v.state = result
      v.notice = notice
      return true
    } catch (cause) {
      if (action !== 'sessions' || !this.scanCancelled) this.fail(cause, context)
      return false
    } finally {
      v.repairProgress = null
      v.busy = ''
    }
  }

  private async runPathChange(action: 'pickHome' | 'pickCc' | 'resetPaths'): Promise<boolean> {
    const v = this.view
    if (!this.idle() || v.preview) return false
    const before = clone(v.state)
    v.busy = action
    v.error = ''
    v.notice = null
    try {
      const result = await this.send(action, '')
      if (!isSnapshot(result)) throw new Error('MALFORMED')
      v.state = result
      if (!result.pathChange) return false
      v.preview = { kind: 'paths', arg: action, token: result.token, busy: false, before, verified: clone(result) }
      return true
    } catch (cause) {
      this.fail(cause)
      return false
    } finally {
      v.busy = ''
    }
  }

  pause() { return this.run('pause', '') }
  providerDecision(key: string, grant: boolean) {
    const s = this.view.state
    const row = s.catalog?.providers.find(p => p.key === key)
    if (!s.writable || s.backup.recovery !== 'none' || s.status === 'recovery' || !row ||
      row.trusted === grant || (grant && !(row.current && row.available))) return Promise.resolve(false)
    return this.run(grant ? 'trustProvider' : 'revokeProvider', key)
  }

  selectPrimary(key: string) {
    const s = this.view.state
    if (!s.writable || s.status === 'working' || s.backup.recovery !== 'none' ||
      !s.catalog?.accounts.some(a => a.key === key && a.selectable && !a.primary)) return Promise.resolve(false)
    return this.run('selectPrimary', key, {kind: 'primary'})
  }
  orderTrusts(before: string[], after: string[]) {
    const s = this.view.state
    if (s.status === 'working' || s.backup.recovery !== 'none' || before.length < 2 ||
        before.length !== s.trusts.length || before.some((id, i) => s.trusts[i].id !== id) ||
        new Set(before).size !== before.length || after.length !== before.length ||
        new Set(after).size !== before.length || after.some(id => !before.includes(id))) return Promise.resolve(false)
    return this.run('orderTrusts', JSON.stringify({before, after}))
  }
  resume() {
    if (!this.view.state.trusted || !this.view.state.writable) return Promise.resolve(false)
    return this.run('resume', '')
  }
  autostart(on: boolean) { return this.run('autostart', on ? 'true' : 'false') }
  enableWrites() {
    if (!this.view.state.mac || this.view.state.writable) return Promise.resolve(false)
    return this.run('enableWrites', 'yes', { kind: 'writes' })
  }
  language(value: Language) {
    if (value !== 'system' && value !== 'zh' && value !== 'en') return Promise.resolve(false)
    return this.run('language', value)
  }
  pick(folder: 'home' | 'cc') { return this.runPathChange(folder === 'home' ? 'pickHome' : 'pickCc') }
  resetPaths() { return this.runPathChange('resetPaths') }
  candidates() { return this.run('sessions', '', null, 'scan') }
  async cancelScan() {
    if (this.view.busy !== 'sessions' || this.scanCancelled) return
    this.scanCancelled = true
    this.view.repairProgress = null
    // Keep the busy guard until the original read finishes, even if cancellation races it.
    try { await this.desktop.send('cancelScan', '') }
    catch (cause) { if (this.view.busy === 'sessions') this.fail(cause) }
  }
  revokeTransfers(id: string) {
    if (!this.view.state.trusts.some(t => t.id === id && t.transferCount)) return Promise.resolve(false)
    return this.run('revokeTransfers', id)
  }

  revoke(id: string) {
    if (!this.view.state.trusts.some(trust => trust.id === id)) return Promise.resolve(false)
    const isCurrent = id === this.view.state.currentTrust
    return this.run('revoke', id, { kind: 'revoked', current: isCurrent })
  }

  dismissError() { this.view.error = '' }
  dismissNotice() { this.view.notice = null }
}
