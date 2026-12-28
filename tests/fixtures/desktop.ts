import type {Page} from '@playwright/test'
import {emptySnapshot, type WireSnapshot} from '../../src/contract'

export async function desktop(page: Page, overrides: Partial<WireSnapshot> = {}) {
  const snapshot: WireSnapshot = {
    ...emptySnapshot, language: 'zh', writable: true, paused: false, status: 'confirm',
    primary: 'p***@example.com · 18da', active: 'w***@example.com · 38ef',
    provider: 'custom', providerName: 'Acme Relay', endpoint: 'https://relay.example/v1', source: 'last',
    threads: 18, busy: 2, files: 19, rows: 16,
    backup: {...emptySnapshot.backup, bytes: 98_040_102, free: 18_000_000_000},
    ...overrides,
  }
  await page.addInitScript(state => {
    const calls: string[] = []
    let maximized = false
    const caption: string[] = []
    let proposedRule = state.followArchived
    let days = state.retention
    let keep = state.retentionCount
    let deleteId = ''
    const initial = structuredClone(state)
    let repairing: string[] = []
    const callbacks = new Map<number, (event: any) => void>()
    let nextCallback = 0
    let snapshotId = 0
    let progressId = 0
    Object.assign(window, {
      calls, caption,
      pushSnapshot: (changes: Partial<typeof state>) => callbacks.get(snapshotId)!({payload:structuredClone({...state,...changes})}),
      pushProgress: (counts: unknown) => callbacks.get(progressId)!({payload:counts}),
      __TAURI_INTERNALS__: {
        metadata: {currentWindow: {label: 'main'}},
        transformCallback: (fn: (event: any) => void) => { callbacks.set(++nextCallback, fn); return nextCallback },
        unregisterCallback: (id: number) => callbacks.delete(id),
        runCallback: (id: number, message: unknown) => callbacks.get(id)!(message),
        invoke: async (cmd: string, {action, value, event, handler}: {action: string, value: string, event?:string, handler?:number}) => {
          if (cmd === 'plugin:event|listen' && event === 'snapshot') snapshotId = handler!
          if (cmd === 'plugin:event|listen' && event === 'sync-progress') progressId = handler!
          if (cmd.startsWith('plugin:event|')) return 1
          if (cmd.startsWith('plugin:window|')) {
            const name = cmd.slice('plugin:window|'.length)
            if (name === 'is_maximized') return maximized
            if (name === 'toggle_maximize') maximized = !maximized
            caption.push(name)
            return
          }
          if (cmd !== 'control') throw Error('Unexpected IPC')
          calls.push(action + '/' + value)
          if (action.startsWith('preview')) state.token = 'once'
          if (action === 'pause') Object.assign(state, {status:'paused',paused:true})
          if (action === 'resume') Object.assign(state, {status:'synced',paused:false})
          if (action === 'pickHome' || action === 'pickCc' || action === 'resetPaths') {
            state.token = 'folders'
            const home = action === 'pickCc' ? state.home : '/new/codex'
            const cc = action === 'pickHome' ? state.cc : '/new/cc'
            state.pathChange = { home, cc, previousSqlite: state.home, sqlite: home }
          }
          if (action === 'confirmPaths') {
            if (!state.pathChange || !value || value !== state.token) throw Error('Stale path preview')
            Object.assign(state, {home:state.pathChange.home,cc:state.pathChange.cc,token:'',primary:'',
              trusted:false,trusts:[],paused:true,status:'setup',message:'paths_reset'})
            delete state.pathChange
          }
          if (action === 'cancel') delete state.pathChange
          if (action === 'previewRule') {
            proposedRule = value === 'follow'
            return structuredClone({...state,followArchived:proposedRule})
          }
          if (action === 'previewRetention' || action === 'previewRetentionCount') {
            days = action === 'previewRetention' ? Number(value) : state.retention
            keep = action === 'previewRetentionCount' ? Number(value) : state.retentionCount
            const expired = days === 0 && keep === 0 ? 0 : (state.backup.entries.length > 1 ? 1 : 0)
            return structuredClone({...state,backup:{...state.backup,expired}})
          }
          if (action === 'retention') {
            if (!value || state.token !== value) throw Error('Stale token')
            state.retention = days
            state.retentionCount = keep
            state.token = ''
          }
          if (action === 'previewDeleteBackup') deleteId = value
          if (action === 'deleteBackup') {
            const index = state.backup.entries.findIndex(item => item.id === deleteId)
            if (value !== state.token || !value || index <= 0) throw Error('Protected or stale')
            const [removed] = state.backup.entries.splice(index, 1)
            state.backup.completedCount--
            state.backup.bytes -= removed.bytes
            state.token = deleteId = ''
          }
          if (action === 'status') return structuredClone({...state,sessions:[],scanChecked:0,scanBusy:0,scanFailed:0})
          if (action === 'sessions') {
            Object.assign(state,{sessions:initial.sessions,scanChecked:initial.scanChecked,scanBusy:initial.scanBusy,scanFailed:initial.scanFailed})
          }
          if (action === 'previewRepair') {
            repairing=JSON.parse(value) as string[]
            const selected = new Set(repairing)
            const matches=state.sessions.filter(s=>selected.has(s.id))
            if (!matches.length || matches.length!==repairing.length) throw Error('Bad repair selection')
            state.repairs=selected.has('clean') ? 0 : matches.reduce((n,item)=>n+item.hits,0)
            const threads=state.repairs ? matches.length : 0
            Object.assign(state,{sessions:[],scanChecked:0,scanBusy:0,scanFailed:0,threads,files:threads,
              archives:matches.filter(s=>s.archived).length,busy:0,rows:0})
          }
          if (action === 'repair') {
            if (!value || state.token !== value || !state.repairs || !repairing.length) throw Error('Stale token')
            initial.sessions=initial.sessions.filter(item=>!repairing.includes(item.id))
          }
          if ((action === 'repair' || action === 'cancel') && repairing.length) {
            repairing=[]
            Object.assign(state,{token:'',repairs:0,files:initial.files,threads:initial.threads,archives:initial.archives})
          }
          if (action === 'autostart') state.autostart = value === 'true'
          if (action === 'enableWrites') state.writable = true
          if (action === 'trustProvider' || action === 'revokeProvider') {
            const api = state.catalog?.providers.find(p => p.key === value)
            if (!api || !state.writable || (action === 'trustProvider' && !api.current)) throw Error('target_changed')
            api.trusted = action === 'trustProvider'
            api.authorized = false
            if (api.current) Object.assign(state, {providerTrusted:api.trusted,currentTrust:'',trusted:false})
          }
          if (action === 'revokeTransfers') {
            const row = state.trusts.find(t => t.id === value && t.transferCount)
            if (!row) throw Error('trust_not_found')
            row.transferCount = 0
            if (value === state.currentTrust) state.paused = true
          }
          if (action === 'approveOwnership') {
            if (!state.token || state.token !== value || !state.transfers?.length || state.currentTrust) throw Error('preview_changed')
            Object.assign(state,{status:'paused',paused:true,token:'',currentTrust:'approved',message:'ownership_saved'})
            const api = state.catalog?.providers.find(p => p.current)
            if (api) api.authorized = true
          }
          if (action === 'selectPrimary') {
            const next = state.catalog?.accounts.find(a => a.key === value && a.selectable && !a.primary)
            if (!next || !state.writable) throw Error('Invalid account')
            for (const a of state.catalog!.accounts) a.primary = a === next
            Object.assign(state, {primary:next.label,active:state.login || state.active || next.label,
              trusted:false,currentTrust:'',paused:true,status:'paused',token:'',message:'primary_selected'})
          }
          if (action === 'orderTrusts') {
            const {before, after} = JSON.parse(value) as { before:string[]; after:string[] }
            const entries = new Map(state.trusts.map(item => [item.id, item]))
            if (JSON.stringify(before) !== JSON.stringify([...entries.keys()]) || after.length !== before.length ||
              new Set(after).size !== after.length || !after.every(id => entries.has(id))) throw Error('Invalid order')
            state.trusts = after.map(id => entries.get(id)!)
          }
          if (action === 'revoke') {
            state.trusts = state.trusts.filter(x=>x.id!==value)
            if (value === state.currentTrust) { state.paused = true; state.trusted = false; state.currentTrust = '' }
          }
          if (action === 'previewBind') {
            state.token = value || 'initial'
            state.primary = state.login
            proposedRule = state.followArchived = value === 'follow'
            state.status = 'confirm'
          }
          if (action === 'cancel') state.token = ''
          if (action === 'language') state.language = value as WireSnapshot['language']
          if (action === 'confirm' || action === 'confirmTransfer') {
            if (Boolean(state.transfers?.length) !== (action === 'confirmTransfer')) throw Error('transfer_required')
            if (state.transfers) state.transfers = []
            if (value !== state.token || !state.token) throw Error('Stale token')
            Object.assign(state, {followArchived:proposedRule,trusted: true, paused:false, status: 'synced', token: '', threads: 0, archives:0, files: 0, rows: 0, busy: 0})
          }
          return structuredClone(state)
        },
      },
    })
  }, snapshot)
  await page.goto('/')
}
