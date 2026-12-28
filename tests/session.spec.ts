import { test as it, expect } from '@playwright/test'
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { emptySnapshot, isSnapshot, type ControlAction, type WireSnapshot } from '../src/contract'
import {
  backendKeys, bytesText, copy, failureMessage, formatNotice,
  relayWarningText, retentionRuleSummary,
} from '../src/copy'
import { createView, previewCurrent, Session } from '../src/session'

function snapshot(overrides: Partial<WireSnapshot> = {}): WireSnapshot {
  return { ...emptySnapshot, ...overrides, backup: { ...emptySnapshot.backup, ...overrides.backup } }
}

function harness(initial: WireSnapshot, handler: (action: ControlAction, value: string) => WireSnapshot) {
  const calls: [ControlAction, string][] = []
  const send = (async (action: ControlAction, value: string) => {
    calls.push([action, value])
    return handler(action, value)
  })
  const view = createView(initial, 'ready')
  return { view, session: new Session(view, { send }), calls }
}

const ready = snapshot({
  status: 'ready', writable: true, trusted: true, primary: 'Primary account', login: 'Official login',
  active: 'Work account', provider: 'custom', providerName: 'Relay A', endpoint: 'https://relay.test/v1', source: 'current',
  threads: 2, archives: 1, files: 1, rows: 3, busy: 1,
})

it.describe('wire contract', () => {
  it('ignores invalid, regressing, cancelled and stale progress even during a new scan', async () => {
    const view = createView(ready, 'ready')
    let report!: (counts: unknown) => void
    let finish!: (state: WireSnapshot) => void
    const session = new Session(view, {send: async (action, _, progress) => {
      if (action === 'cancelScan') return ready
      report = progress!
      return new Promise<WireSnapshot>(resolve => { finish = resolve })
    }})
    const first = session.candidates()
    for (const bad of [null, [], [1], [-1,2], [1.5,2], [1,'2'], [3,2], [1,Infinity], [0,2,5]]) report(bad)
    expect(view.repairProgress).toBeNull()
    report([1, 4])
    report([0, 4])
    report([2, 5])
    expect(view.repairProgress).toEqual({phase:'scan', processed:1, total:4})
    const stale = report
    await session.cancelScan()
    stale([2, 4])
    expect(view.repairProgress).toBeNull()
    finish(ready)
    expect(await first).toBe(false)
    const second = session.candidates()
    stale([4, 4])
    expect(view.repairProgress).toBeNull()
    report([0, 0])
    expect(view.repairProgress).toEqual({phase:'scan', processed:0, total:0})
    finish(ready)
    expect(await second).toBe(true)
    expect(view.repairProgress).toBeNull()
  })

  it('accepts a complete snapshot including structured trusts and rejects malformed state', () => {
    expect(isSnapshot(snapshot())).toBe(true)
    expect(isSnapshot({ ...snapshot(), backup: null })).toBe(false)
    expect(isSnapshot({ ...snapshot(), status: 'mystery' })).toBe(false)
    expect(isSnapshot({ ...snapshot(), providerName: 123 })).toBe(false)
    expect(isSnapshot({ ...snapshot(), token: null })).toBe(false)
    expect(isSnapshot({ ...snapshot(), threads: -1 })).toBe(false)
    expect(isSnapshot({ ...ready, profiles: [{id: ready.login, name: 'Lin', email: 'lin@example.org'}] })).toBe(true)
    expect(isSnapshot({ ...ready, profiles: [{id: 'unrelated', name: 'Lin', email: 'lin@example.org'}] })).toBe(false)
    expect(isSnapshot({ ...ready, profiles: [{id: ready.login, name: 42, email: 'lin@example.org'}] })).toBe(false)
    expect(isSnapshot({
      ...ready,
      trusts: [{ id: 't1', title: 'legacy', provider: 'custom', providerName: 'GW', endpoint: 'https://gw.test/v1', primary: 'p', active: 'a', rule: 'follow', current: true }],
      profiles: [{ id: 'a', name: 'Alice', email: 'alice@example.test' }],
    })).toBe(true)
    expect(isSnapshot({
      ...ready,
      trusts: [{ id: 't1', title: 'legacy', provider: 'bogus' }],
    })).toBe(false)
    expect(isSnapshot({
      ...ready,
      trusts: [{ id: 't1', title: 'legacy', rule: 'bogus' }],
    })).toBe(false)
    const match = {id: 'a', title: 'test', hits: 1}
    expect(isSnapshot({ ...ready, scanChecked: 4, sessions: [match] })).toBe(true)
    expect(isSnapshot({ ...ready, scanChecked: 4, sessions: [match, match] })).toBe(false)
    expect(isSnapshot({ ...ready, scanChecked: 4, sessions: [{...match, updatedAt: -1}] })).toBe(false)
    expect(isSnapshot({ ...ready, scanChecked: 4, sessions: [{...match, archived: 'no'}] })).toBe(false)
    for (const hits of [0, undefined, -1, 1.5, '2']) {
      expect(isSnapshot({ ...ready, scanChecked: 4, sessions: [{...match, hits}] })).toBe(false)
    }
    expect(isSnapshot({ ...ready, scanFailed: -1 })).toBe(false)
    const entry = {id:'1'.repeat(32),completed:1700000000000, files:2, rows:4, bytes:512}
    const backup = {...emptySnapshot.backup,completedCount:1,entries:[entry]}
    expect(isSnapshot({...snapshot(),backup})).toBe(true)
    expect(isSnapshot({...snapshot(),backup:{...backup,entries:[{...entry,completed:-1}]}})).toBe(false)
    expect(isSnapshot({...snapshot(),backup:{...backup,completedCount:2}})).toBe(false)
    expect(isSnapshot({...snapshot(),backup:{...backup,entries:[{...entry,id:'../folder'}]}})).toBe(false)
    expect(isSnapshot({...snapshot(),backup:{...backup,entries:[entry,entry],completedCount:2}})).toBe(false)
    expect(isSnapshot({...snapshot(),retentionCount:2})).toBe(false)
    expect(isSnapshot({...snapshot(),busyTitles:[null]})).toBe(false)
  })
})

it.describe('explicit preview and confirmation', () => {
  it('separates ordinary preview from confirm, clears routine sync toast, and uses the issued token', async () => {
    const previewState = snapshot({ ...ready, token: 'sync-1' })
    const finalState = snapshot({ ...ready, status: 'synced', threads: 0, archives: 0, files: 0, rows: 0, busy: 0 })
    const h = harness(ready, action => {
      if (action === 'preview') return previewState
      if (action === 'confirm') return finalState
      throw new Error('unexpected action')
    })
    expect(await h.session.previewSync()).toBe(true)
    expect(h.calls).toEqual([['preview', '']])
    expect(h.view.preview?.token).toBe('sync-1')
    expect(h.view.state.status).toBe('ready')

    expect(await h.session.confirm()).toBe(true)
    expect(h.calls).toEqual([['preview', ''], ['confirm', 'sync-1']])
    expect(h.view.preview).toBeNull()
    expect(h.view.state.status).toBe('synced')
    expect(h.view.notice).toBeNull()
  })

  it('only suggests reopening stale sessions after a new target actually updates sessions', async () => {
    const initial = { ...ready, trusted:false, status:'waiting' as const }
    for (const threads of [0, 2]) {
      const v = harness(initial, action => action === 'preview'
        ? { ...initial, token:'trust', threads, busy:0, files:threads, rows:0, archives:0 }
        : { ...ready, status:'synced', threads:0, busy:0, files:0, rows:0, archives:0 })
      expect(await v.session.previewSync()).toBe(true)
      expect(await v.session.confirm()).toBe(true)
      if (threads) expect(formatNotice(v.view.notice!, 'zh')).toContain('若 Codex 仍显示旧内容')
      else expect(v.view.notice).toBeNull()
    }
  })

  it('refuses an empty preview token and never opens a confirmation', async () => {
    const h = harness(ready, () => snapshot({ ...ready, token: '   ' }))
    expect(await h.session.previewSync()).toBe(false)
    expect(h.calls).toEqual([['preview', '']])
    expect(h.view.preview).toBeNull()
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toEqual([['preview', '']])
  })

  it('confirms bindings and rules through confirm(token) with accurate notices', async () => {
    const bindPreview = snapshot({ ...ready, token: 'bind-1' })
    const bound = snapshot({ ...ready, primary: 'Official login' })
    const binding = harness(snapshot({ ...ready, primary: '' }), action =>
      action === 'previewBind' ? bindPreview : action === 'confirm' ? bound : snapshot())
    expect(await binding.session.previewBind()).toBe(true)
    expect(await binding.session.confirm()).toBe(true)
    expect(binding.calls).toEqual([['previewBind', ''], ['confirm', 'bind-1']])
    expect(binding.view.state.primary).toBe('Official login')
    expect(binding.view.notice).toEqual({ kind: 'bind', rebind: false })

    const initial = snapshot({ ...ready, followArchived: false, paused: true })
    const rulePreview = snapshot({ ...initial, token: 'rule-1' })
    const ruleApplied = snapshot({ ...initial, followArchived: true, paused: false })
    const rules = harness(initial, action => action === 'previewRule' ? rulePreview : action === 'confirm' ? ruleApplied : snapshot())
    expect(await rules.session.previewRule('follow')).toBe(true)
    expect(await rules.session.confirm()).toBe(true)
    expect(rules.calls).toEqual([['previewRule', 'follow'], ['confirm', 'rule-1']])
    expect(rules.view.state.followArchived).toBe(true)
    expect(rules.view.notice).toEqual({ kind: 'rule', resumed: true })
  })

  it('reports actual deleted count on retention and suppresses toast on cancelled or unchanged paths', async () => {
    const entryA = { id: 'a'.repeat(32), completed: 20, bytes: 300, files: 1, rows: 1 }
    const entryB = { id: 'b'.repeat(32), completed: 10, bytes: 300, files: 1, rows: 1 }
    const start = snapshot({ ...ready, backup: { ...ready.backup, completedCount: 2, entries: [entryA, entryB] } })
    const preview = snapshot({ ...start, token: 'cleanup-1', backup: { ...start.backup, expired: 1 } })
    const done = snapshot({ ...start, retention: 30, backup: { ...start.backup, completedCount: 1, entries: [entryA], expired: 0 } })
    const retention = harness(start, action => action === 'previewRetention' ? preview : action === 'retention' ? done : snapshot())
    expect(await retention.session.previewRetention(30)).toBe(true)
    expect(await retention.session.confirm()).toBe(true)
    expect(retention.view.notice).toEqual({ kind: 'retention', count: 1 })
    expect(formatNotice(retention.view.notice!, 'en')).toBe('Settings saved. Deleted 1 backup and matching records.')

    // Cancelled picker returns unchanged snapshot -> no success toast.
    const unchanged = harness(start, () => start)
    expect(await unchanged.session.pick('home')).toBe(false)
    expect(unchanged.view.notice).toBeNull()

    // Folder changes retain the original scope until the dedicated confirmation.
    const moved = snapshot({ ...start, home: '/new/codex', primary: '', message: 'paths_reset' })
    const proposed = snapshot({ ...start, token: 'folders-1', pathChange: {
      home: moved.home, cc: start.cc, previousSqlite: start.home, sqlite: moved.home,
    } })
    expect(isSnapshot({ ...proposed, token: '' })).toBe(false)
    expect(isSnapshot({ ...proposed, pathChange: {home:5} })).toBe(false)
    const changed = harness(start, action => action === 'pickHome' ? proposed : moved)
    expect(await changed.session.pick('home')).toBe(true)
    expect(changed.view.state.primary).toBe(start.primary)
    expect(changed.view.preview?.kind).toBe('paths')
    expect(changed.view.notice).toBeNull()
    expect(await changed.session.confirm()).toBe(true)
    expect(changed.calls).toEqual([['pickHome', ''], ['confirmPaths', 'folders-1']])
    expect(changed.view.notice).toEqual({ kind: 'paths', reset: true })
    const stale = harness(start, action => action === 'pickCc' ? proposed : start)
    expect(await stale.session.pick('cc')).toBe(true)
    stale.session.accept(snapshot({...proposed, pathChange:{...proposed.pathChange!, cc:'/different'}}))
    expect(await stale.session.confirm()).toBe(false)
    expect(await stale.session.cancel()).toBe(true)
    expect(stale.calls).toEqual([['pickCc', ''], ['cancel', '']])
    expect(stale.view.notice).toBeNull()
  })

  it('dismisses an expired preview locally without cancelling a new background sync', async () => {
    const {session,view,calls} = harness(ready, () => snapshot({...ready, token:'once'}))
    await session.previewSync()
    session.accept(snapshot({...ready,status:'working', token:''}))
    expect(await session.confirm()).toBe(false)
    expect(await session.cancel()).toBe(true)
    expect(view.preview).toBeNull()
    expect(view.state.status).toBe('working')
    expect(calls).toEqual([['preview','']])
  })

  it('uses dedicated confirmation actions for repair and records current flag on revoke', async () => {
    const withSession = snapshot({ ...ready, scanChecked: 5, sessions: [{ id: 'session-1', title: 'Synthetic session', hits: 2 }], repairs: 2 })
    const repairPreview = snapshot({ ...withSession, token: 'repair-1', sessions: [], threads: 1, rows: 0, busy: 0 })
    const repaired = snapshot({ ...withSession, repairs: 0, sessions: [] })
    const repair = harness(withSession, action => action === 'previewRepair' ? repairPreview : action === 'repair' ? repaired : snapshot())
    expect(await repair.session.previewRepair(['session-1'])).toBe(true)
    expect(await repair.session.confirm()).toBe(true)
    expect(repair.calls).toEqual([['previewRepair', '["session-1"]'], ['repair', 'repair-1']])
    expect(repair.view.state.repairs).toBe(0)
    expect(repair.view.notice).toEqual({ kind: 'repair', count: 1 })

    const withTrusts = snapshot({
      ...ready,
      currentTrust: 'cur',
      trusts: [{ id: 'cur', title: 'a' }, { id: 'old', title: 'b' }],
    })
    const rev = harness(withTrusts, (_, val) => snapshot({
      ...withTrusts,
      trusts: withTrusts.trusts.filter(item => item.id !== val),
    }))
    await rev.session.revoke('old')
    expect(rev.view.notice).toEqual({ kind: 'revoked', current: false })
    await rev.session.revoke('cur')
    expect(rev.view.notice).toEqual({ kind: 'revoked', current: true })
  })
})

it.describe('stale and rejected confirmations', () => {
  it('only previews distinct hits in scan order, and confirms that fixed batch with one token', async () => {
    const first = {id:'one',title:'First',hits:2}
    const second = {id:'two',title:'Second',hits:3}
    const scan = snapshot({...ready,scanChecked:3,sessions:[first,second]})
    const preview = snapshot({...ready,token:'batch',repairs:5,busy:0,rows:0,files:2})
    const h = harness(scan, a=>a==='previewRepair' ? preview : ready)
    for(const invalid of [[],['one','one'],['one','unknown'],['*']]) {
      expect(await h.session.previewRepair(invalid)).toBe(false)
    }
    expect(h.calls).toHaveLength(0)
    const ids=['two','one']
    expect(await h.session.previewRepair(ids)).toBe(true)
    ids.pop()
    expect(h.view.preview?.repairIds).toEqual(['one','two'])
    expect(h.calls).toEqual([['previewRepair','["one","two"]']])
    expect(await h.session.confirm()).toBe(true)
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toEqual([['previewRepair','["one","two"]'],['repair','batch']])
  })

  it('a partial or enlarged repair plan never becomes confirmable', async () => {
    const scan = snapshot({...ready,scanChecked:1,sessions:[{id:'one',title:'Title',hits:2}]})
    for(const diff of [{threads:2},{repairs:1},{busy:1},{rows:1}]) {
      const preview=snapshot({...ready,token:'bad',repairs:2,threads:1,busy:0,rows:0,...diff})
      const h=harness(scan,a=>a==='previewRepair' ? preview : ready)
      expect(await h.session.previewRepair(['one'])).toBe(false)
      expect(h.view.preview).toBeNull()
      expect(await h.session.confirm()).toBe(false)
      expect(h.calls).toEqual([['previewRepair','["one"]'],['cancel','']])
    }
  })

  it('never displays an unconfirmed archive rule while cancel is pending', async () => {
    const before = snapshot({...ready, followArchived:true})
    const review = snapshot({...before,followArchived:false,token:'archive-change'})
    const h = harness(before, action => action === 'previewRule' ? review : before)
    await h.session.previewRule('fixed')
    expect(h.view.preview?.verified.followArchived).toBe(false)
    const pending = h.session.cancel()
    expect(h.view.cancelling).toBe(true)
    expect(h.view.state.followArchived).toBe(true)
    expect(h.view.state.token).toBe('')
    expect(await pending).toBe(true)
  })

  it('keeps a target preview valid while free space changes', async () => {
    const planned = snapshot({ ...ready, token:'approved-scope' })
    const h=harness(ready,()=>planned)
    await h.session.previewSync()
    h.session.accept(snapshot({...planned,backup:{...planned.backup,free:987654321}}))
    expect(previewCurrent(h.view.preview!,h.view.state)).toBe(true)
    h.session.accept(snapshot({...planned,rows:42}))
    expect(previewCurrent(h.view.preview!,h.view.state)).toBe(false)
  })

  it('refuses a changed backup count or a changed deletion target without sending a write', async () => {
    const latest = {id:'a'.repeat(32),completed:20,bytes:300,files:1,rows:1}
    const old = {...latest,id:'b'.repeat(32),completed:10}
    const backup = {...ready.backup,completedCount:2,entries:[latest,old]}
    const start = snapshot({...ready,backup})
    const review = snapshot({...start,token:'limited',backup:{...backup,expired:1}})
    const count = harness(start,()=>review)
    expect(await count.session.previewRetentionCount(1)).toBe(true)
    count.session.accept(snapshot({...review,backup:{...backup,expired:0}}))
    expect(await count.session.confirm()).toBe(false)
    expect(count.calls).toEqual([['previewRetentionCount','1']])
    const single = harness(start,()=>review)
    expect(await single.session.previewDeleteBackup(latest.id)).toBe(false)
    expect(await single.session.previewDeleteBackup(old.id)).toBe(true)
    single.session.accept(snapshot({...review,backup:{...backup,entries:[latest,{...old,bytes:900}]}}))
    expect(await single.session.confirm()).toBe(false)
    expect(single.calls).toEqual([['previewDeleteBackup',old.id]])
  })

  it('invalidates a preview when a pushed target changes, requiring cancel', async () => {
    const previewState = snapshot({ ...ready, token: 'sync-stale' })
    const moved = snapshot({ ...previewState, endpoint: 'https://another-relay.test/v1' })
    const h = harness(ready, action => action === 'preview' ? previewState : action === 'cancel' ? snapshot({ ...moved, token: '' }) : snapshot())
    expect(await h.session.previewSync()).toBe(true)
    h.session.accept(moved)
    expect(h.view.preview && previewCurrent(h.view.preview, h.view.state)).toBe(false)
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toEqual([['preview', '']])
    expect(await h.session.cancel()).toBe(true)
    expect(h.calls).toEqual([['preview', ''], ['cancel', '']])
    expect(h.view.preview).toBeNull()
  })

  it('discards a rejected token, best-effort cancels, and can preview again', async () => {
    let attempts = 0
    const h = harness(ready, action => {
      if (action === 'preview') return snapshot({ ...ready, token: `sync-${++attempts}` })
      if (action === 'cancel') return snapshot({ ...ready, token: '' })
      throw 'preview_expired'
    })
    expect(await h.session.previewSync()).toBe(true)
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toEqual([['preview', ''], ['confirm', 'sync-1'], ['cancel', '']])
    expect(h.view.preview).toBeNull()
    expect(h.view.error).toMatch(/预览已过期|Preview expired/i)
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toHaveLength(3)

    expect(await h.session.previewSync()).toBe(true)
    expect(h.view.preview?.token).toBe('sync-2')
    expect(h.view.error).toBe('')
  })

  it('does not turn a refresh response into a confirmable preview', async () => {
    const cached = snapshot({ ...ready, status: 'confirm', trusted: false, token: 'backend-token', threads: 1 })
    const h = harness(cached, action => {
      if (action === 'refresh') return snapshot({ ...cached, token: 'another-backend-token' })
      throw new Error('unexpected action')
    })
    expect(await h.session.refresh()).toBe(true)
    expect(h.calls).toEqual([['refresh', '']])
    expect(h.view.preview).toBeNull()
    expect(await h.session.confirm()).toBe(false)
    expect(h.calls).toEqual([['refresh', '']])
  })
})

it.describe('recovery and trusted resume', () => {
  const mixed = snapshot({
    ...ready, status: 'recovery', threads: 1, archives: 0, files: 1, rows: 2,
    backup: { ...ready.backup, recovery: 'mixed', token: 'backup-token', bytes: 4096 },
  })

  it('opens recovery from the checked snapshot and confirms with backup.token', async () => {
    const recovered = snapshot({ ...mixed, status: 'paused', paused: true, threads: 0, files: 0, rows: 0, backup: { ...mixed.backup, recovery: 'none', token: '' } })
    const h = harness(mixed, action => action === 'recover' ? recovered : snapshot())
    expect(h.session.openRecovery()).toBe(true)
    expect(h.calls).toEqual([])
    expect(await h.session.confirm()).toBe(true)
    expect(h.calls).toEqual([['recover', 'backup-token']])
    expect(h.view.state.status).toBe('paused')
    expect(h.view.notice).toEqual({ kind: 'recovery', recoveryKind: 'mixed' })
  })

  it('keeps conflicts and missing backup tokens read-only', async () => {
    for (const backup of [
      { ...mixed.backup, recovery: 'conflict' as const, token: 'conflict-token' },
      { ...mixed.backup, recovery: 'before' as const, token: '' },
    ]) {
      const h = harness(snapshot({ ...mixed, backup }), () => { throw new Error('no confirmation allowed') })
      expect(h.session.openRecovery()).toBe(true)
      expect(await h.session.confirm()).toBe(false)
      expect(h.calls).toEqual([])
    }
  })

  it('resumes only writable trusted targets and keeps refresh explicit', async () => {
    const paused = snapshot({ ...ready, status: 'paused', paused: true, trusted: false })
    const untrusted = harness(paused, () => snapshot())
    expect(await untrusted.session.resume()).toBe(false)
    expect(untrusted.calls).toEqual([])

    const trusted = snapshot({ ...paused, trusted: true })
    const resumed = harness(trusted, action => action === 'resume' ? snapshot({ ...trusted, status: 'ready', paused: false }) : snapshot())
    expect(await resumed.session.resume()).toBe(true)
    expect(resumed.calls).toEqual([['resume', '']])
  })
})

it.describe('bilingual copy, error mappings and formatting', () => {
  it('covers every backend error code with non-empty bilingual text, no placeholders and US English', () => {
    const codes = Object.keys(backendKeys)
    expect(codes.length).toBeGreaterThanOrEqual(125)
    const british = /\b(recognised|unrecognised|initialising|initialise|authorise|authorisation)\b/i
    for (const code of codes) {
      for (const lang of ['zh', 'en'] as const) {
        const text = failureMessage(code, lang)
        expect(text.trim().length, `${code} (${lang})`).toBeGreaterThan(0)
        expect(text, `${code} (${lang})`).not.toMatch(/\{[a-zA-Z_]+\}/)
        if (code.includes('.') || code.includes('_')) {
          expect(text, `${code} (${lang})`).not.toContain(code)
        }
        if (lang === 'en') expect(text, `${code} US spelling`).not.toMatch(british)
      }
    }
    // authBinding, takeover, redirect and managed must stay distinct.
    for (const lang of ['zh', 'en'] as const) {
      const distinct = new Set([
        failureMessage('error.provider.authBinding', lang),
        failureMessage('error.routing.takeover', lang),
        failureMessage('error.config.redirect', lang),
        failureMessage('error.provider.managed', lang),
      ])
      expect(distinct.size).toBe(4)
    }
  })

  it('uses context-specific copy for malformed responses, bind, repair, recovery and auto-retry', () => {
    expect(failureMessage(new Error('MALFORMED'), 'zh', 'connect')).toBe('无法读取本地状态。请重新打开应用。')
    expect(failureMessage(new Error('MALFORMED'), 'zh', 'commit')).toContain('无法确认操作结果')
    expect(failureMessage(new Error('MALFORMED'), 'zh', 'commit')).not.toContain('未更改任何内容')
    expect(failureMessage('provider_unconfirmed', 'zh', 'bind')).toContain('OpenAI')
    expect(failureMessage('sessions_busy', 'zh', 'repair')).toContain('重新扫描')
    expect(failureMessage('sessions_busy', 'zh', 'recovery')).toContain('恢复状态')
    expect(failureMessage('settings_write_failed', 'zh', 'commit')).toContain('会话可能已更新')
    expect(failureMessage('settings_write_failed', 'zh', 'recovery')).toContain('尚未执行恢复')
    expect(failureMessage('settings_write_failed', 'en', 'recovery')).toContain('Recovery hasn’t started')
    expect(failureMessage('file_changed', 'zh', 'sync')).toContain('会自动重试')
    expect(failureMessage('file_changed', 'en', 'sync')).toContain('Auto-sync will try again')
    expect(failureMessage('error.routing.pending', 'zh')).toContain('等 CC Switch 完成切换')
    expect(failureMessage('backup_protected', 'zh')).toContain('最近一份可用备份')
    expect(failureMessage('cleanup_failed', 'zh', 'deleteBackup')).toContain('删除未完成')
    expect(failureMessage('settings_after_sync', 'zh')).toContain('会话已更新')
    expect(failureMessage('settings_after_repair', 'zh')).toContain('会话已修复')
    expect(failureMessage('settings_write_failed', 'zh', 'repairCommit')).toContain('修复可能已生效')
    expect(failureMessage('retention_save_after_delete', 'en')).toContain('were deleted')
    expect(failureMessage('settings_write_failed', 'zh', 'retention')).not.toContain('已删除')
    expect(failureMessage('settings_write_failed', 'zh', 'cleanup')).toContain('可能已删除')
    expect(failureMessage('preview_changed', 'zh', 'repairCommit')).toContain('重新打开')
    expect(failureMessage('preview_changed', 'zh', 'deleteBackup')).toContain('重新选择')
    expect(failureMessage('preview_changed', 'zh', 'retention')).toContain('保留规则')
    expect(failureMessage('unknown-connection-error', 'zh', 'connect')).not.toContain('同步概览')
    expect(copy('zh')('error.cleanupFailed')).toContain('部分备份可能已删除')
    expect(relayWarningText('Acme Gateway', 'zh')).toContain('「Acme Gateway」')
    expect(relayWarningText('Acme Gateway', 'en')).toContain('Acme Gateway')
  })

  it('formats singular byte units and all four retention rule combinations', () => {
    expect(bytesText(0, 'en')).toBe('0 bytes')
    expect(bytesText(1, 'en')).toBe('1 byte')
    expect(bytesText(2, 'en')).toBe('2 bytes')
    expect(retentionRuleSummary(0, 0, 'zh')).toBe('已关闭自动清理。')
    expect(retentionRuleSummary(30, 0, 'zh')).toContain('超过 30 天')
    expect(retentionRuleSummary(30, 0, 'zh')).not.toContain('超出')
    expect(retentionRuleSummary(0, 5, 'zh')).toContain('最近 5 份之外')
    expect(retentionRuleSummary(0, 5, 'zh')).not.toContain('超过')
    expect(retentionRuleSummary(30, 5, 'zh')).toContain('超过 30 天或排在最近 5 份之外')
    expect(retentionRuleSummary(30, 5, 'en')).toContain('older than 30 days or beyond the latest 5')
  })

  it('maps every error code emitted by Rust backend sources including index_verify_failed', () => {
    const rustFiles = [
      'src-tauri/src/environment.rs',
      'src-tauri/src/storage.rs',
      'src-tauri/src/service.rs',
      'src-tauri/src/service/state.rs',
      'src-tauri/src/service/directory.rs',
      'src-tauri/src/service/permissions.rs',
      'src-tauri/src/service/candidates.rs',
      'src-tauri/src/desktop.rs',
    ]
    const patterns = [
      /bail!\s*\(\s*"([^"]+)"/gs,
      /anyhow!\s*\(\s*"([^"]+)"/gs,
      /invalid\s*\(\s*"([^"]+)"/gs,
      /ensure!\s*\([^;]+,\s*"([^"]+)"\s*\)/gs,
      /Err\s*\(\s*"([^"]+)"/gs,
      /ok_or\s*\(\s*"([^"]+)"/gs,
      /map_err\s*\(\s*\|_\|[^;]*?"([^"]+)"/gs,
    ]
    const discovered = new Set<string>()
    for (const rel of rustFiles) {
      const raw = readFileSync(join(process.cwd(), rel), 'utf8')
      const prod = raw.split(/#\[cfg\(test\)\]\r?\nmod tests \{/)[0]
      for (const pat of patterns) {
        for (const m of prod.matchAll(pat)) {
          const code = m[1]
          if (/^[a-z][a-zA-Z0-9_.-]+$/.test(code) && !['http', 'https', 'tauri'].includes(code)) {
            discovered.add(code)
          }
        }
      }
    }
    expect(discovered.has('index_verify_failed')).toBe(true)
    expect(discovered.size).toBeGreaterThanOrEqual(115)
    for (const code of discovered) {
      expect(Object.prototype.hasOwnProperty.call(backendKeys, code), `missing backend mapping for ${code}`).toBe(true)
      for (const lang of ['zh', 'en'] as const) {
        const msg = failureMessage(code, lang)
        expect(msg.trim().length, `${code} (${lang})`).toBeGreaterThan(0)
        if (code.includes('.') || code.includes('_')) {
          expect(msg, `${code} (${lang})`).not.toContain(code)
        }
      }
    }
    expect(failureMessage('index_verify_failed', 'zh')).toBe('未能核对会话索引。请先检查同步和恢复状态，再决定是否重试。')
    expect(failureMessage('index_verify_failed', 'en')).toContain('session index')
    expect(failureMessage('error.auth.managedMarker', 'zh')).toContain('重新选择该账号')
    expect(failureMessage('error.auth.managedMarker', 'en')).toContain('Select the account again')
    // Unknown internal errors fall back safely without leaking details or claiming no writes occurred.
    const unknownZh = failureMessage('C:\\private\\panic: sqlite locked', 'zh')
    expect(unknownZh).not.toContain('private')
    expect(unknownZh).not.toContain('未更改任何内容')
    expect(unknownZh).toContain('无法确认操作结果')
  })

  it('reports actual confirmed retention deletions independent of older snapshots and handles failures safely', async () => {
    const e = (n: number) => ({ id: String(n).repeat(32), completed: n * 100, files: 1, rows: 1, bytes: 12 })
    // Older snapshot had 2 backups, fresh preview has 3 with 2 expired, result leaves 1 -> must report 2 deleted.
    const prev = snapshot({ ...ready, backup: { ...ready.backup, completedCount: 2, entries: [e(2), e(1)] } })
    const verified = snapshot({ ...ready, token: 'count-1', backup: { ...ready.backup, completedCount: 3, entries: [e(3), e(2), e(1)], expired: 2 } })
    const result = snapshot({ ...ready, retentionCount: 1, backup: { ...ready.backup, completedCount: 1, entries: [e(3)], expired: 0 } })
    const multi = harness(prev, action => action === 'previewRetentionCount' ? verified : result)
    expect(await multi.session.previewRetentionCount(1)).toBe(true)
    expect(await multi.session.confirm()).toBe(true)
    expect(multi.view.notice).toEqual({ kind: 'retention', count: 2 })
    expect(formatNotice(multi.view.notice!, 'zh')).toContain('2 份')
    expect(formatNotice(multi.view.notice!, 'en')).toContain('2 backups')

    // Zero deletions (rule updated only): count 0.
    const zeroPreview = snapshot({ ...prev, token: 'zero-1', backup: { ...prev.backup, expired: 0 } })
    const zeroResult = snapshot({ ...prev, retention: 90, backup: { ...prev.backup, expired: 0 } })
    const zero = harness(prev, action => action === 'previewRetention' ? zeroPreview : zeroResult)
    expect(await zero.session.previewRetention(90)).toBe(true)
    expect(await zero.session.confirm()).toBe(true)
    expect(zero.view.notice).toEqual({ kind: 'retention', count: 0 })
    expect(formatNotice(zero.view.notice!, 'zh')).toBe('已保存备份保留设置。')

    // Only a fully completed, revalidated cleanup can report the exact count on save failure.
    const postDelete = harness({ ...prev, language: 'zh' }, action => {
      if (action === 'previewRetentionCount') return verified
      if (action === 'cancel') return { ...prev, language: 'zh' }
      throw 'retention_save_after_delete'
    })
    expect(await postDelete.session.previewRetentionCount(1)).toBe(true)
    expect(await postDelete.session.confirm()).toBe(false)
    expect(postDelete.view.error).toContain('已删除 2 份备份')
    expect(postDelete.view.error).toContain('保留规则未保存')
    expect(postDelete.view.notice).toBeNull()

    // Partial deletion or an ambiguous failure must not claim success.
    for (const errCode of ['cleanup_failed', 'settings_write_failed', 'preview_changed'] as const) {
      const failed = harness(prev, action => {
        if (action === 'previewRetentionCount') return verified
        if (action === 'cancel') return prev
        throw errCode
      })
      expect(await failed.session.previewRetentionCount(1)).toBe(true)
      expect(await failed.session.confirm()).toBe(false)
      expect(failed.view.notice).toBeNull()
      expect(failed.view.error.length).toBeGreaterThan(0)
      expect(failed.view.error).not.toContain('已删除 2 份备份')
    }
  })

  it('stays silent when cancelling folder pick immediately after a real path reset', async () => {
    const moved = snapshot({ ...ready, home: '/new/codex', primary: '', message: 'paths_reset', trusts: [] })
    const cancelled = harness(moved, () => moved)
    expect(await cancelled.session.pick('home')).toBe(false)
    expect(cancelled.view.notice).toBeNull()
    expect(await cancelled.session.resetPaths()).toBe(false)
    expect(cancelled.view.notice).toBeNull()
  })

  it('distinguishes recovery receipts across before, after and mixed states and honors backend backup.deleted', async () => {
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'before' }, 'zh')).toContain('会话未更改')
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'after' }, 'zh')).toContain('保留完成的更改')
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'mixed' }, 'zh')).toContain('已撤销上次未完成的更新')
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'before' }, 'en')).toContain('not changed')
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'after' }, 'en')).toContain('kept')
    expect(formatNotice({ kind: 'recovery', recoveryKind: 'mixed' }, 'en')).toContain('undone')
    expect(failureMessage('recovery_changed', 'zh')).toContain('恢复状态已变化')
    expect(failureMessage('recovery_changed', 'en')).toContain('Recovery status changed')

    const e = (n: number) => ({ id: String(n).repeat(32), completed: n * 100, files: 1, rows: 1, bytes: 12 })
    const prev = snapshot({ ...ready, backup: { ...ready.backup, completedCount: 2, entries: [e(2), e(1)] } })
    const verified = snapshot({ ...ready, token: 'count-1', backup: { ...ready.backup, completedCount: 3, entries: [e(3), e(2), e(1)], expired: 2 } })
    const result = snapshot({ ...ready, retentionCount: 1, backup: { ...ready.backup, completedCount: 1, entries: [e(3)], expired: 0, deleted: 2 } })
    expect(isSnapshot(result)).toBe(true)
    const h = harness(prev, action => action === 'previewRetentionCount' ? verified : result)
    expect(await h.session.previewRetentionCount(1)).toBe(true)
    expect(await h.session.confirm()).toBe(true)
    expect(h.view.notice).toEqual({ kind: 'retention', count: 2 })
  })

  it('validates real Rust-generated cancel, redacted relay, and backup-error snapshots with runtime isSnapshot', () => {
    const env = { ...process.env }
    delete env.CODEX_HOME
    delete env.CODEX_SQLITE_HOME
    delete env.SUISEI_CRASH_AT
    const run = spawnSync(
      'cargo',
      [
        'test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml',
        '--no-default-features', '--test', 'control',
        '--', 'emit_synthetic_snapshots_for_ts_contract_check', '--exact', '--nocapture',
      ],
      { cwd: process.cwd(), env, encoding: 'utf8' },
    )
    expect(run.status, run.stderr).toBe(0)
    const extract = (prefix: string) => {
      const line = run.stdout.split(/\r?\n/).find(row => row.startsWith(prefix))
      expect(line, `missing ${prefix}`).toBeTruthy()
      return JSON.parse(line!.slice(prefix.length)) as WireSnapshot
    }
    const cancelSnap = extract('SYNTHETIC_SNAPSHOT_CANCEL=')
    expect(isSnapshot(cancelSnap)).toBe(true)
    expect(cancelSnap.paused).toBe(true)

    const redactedSnap = extract('SYNTHETIC_SNAPSHOT_REDACTED=')
    expect(isSnapshot(redactedSnap)).toBe(true)
    expect(redactedSnap.endpoint).toContain('•••')
    expect(JSON.stringify(redactedSnap)).not.toContain('synthetic-never-send-or-persist')

    const transfer = extract('SYNTHETIC_SNAPSHOT_TRANSFER=')
    expect(isSnapshot(transfer)).toBe(true)
    expect(transfer.providerTrusted).toBe(true)
    expect(transfer.trusted).toBe(false)
    expect(transfer.catalog?.providers.find(p => p.current)?.authorized).toBe(false)
    expect(transfer.transfers).toEqual([{ from: transfer.primary, to: transfer.active, count: 1, reusable: true }])
    expect(JSON.stringify(transfer)).not.toContain('synthetic-never-send-or-persist')

    const backupErrSnap = extract('SYNTHETIC_SNAPSHOT_BACKUP_ERR=')
    expect(isSnapshot(backupErrSnap)).toBe(true)
    expect(backupErrSnap.backup.error).toBe('path_redirected')
  })
})
