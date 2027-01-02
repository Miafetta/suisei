import {test, expect, type Page} from '@playwright/test'
import {emptySnapshot, type WireSnapshot} from '../src/contract'

import {desktop} from './fixtures/desktop'

// Drive each request's actual Tauri JS channel and hold its response until the next assertion.
async function holdRepairSteps(page: Page) {
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__
    const invoke = api.invoke
    api.invoke = async (cmd: string, args: any) => {
      if (!['repair','sessions','preview','confirm'].includes(args?.action)) return invoke(cmd, args)
      const id = args.progress.id
      let index = 0
      await new Promise<void>(resolve => {
        api.advance = (counts: number[] | null) => {
          if (counts) api.runCallback(id, { index: index++, message: counts })
          else {
            api.runCallback(id, { index, end: true })
            delete api.advance
            resolve()
          }
        }
      })
      return invoke(cmd, args)
    }
  })
  return async (counts: [number, number] | null) => {
    await page.waitForFunction(() => Boolean((window as any).__TAURI_INTERNALS__.advance))
    await page.evaluate(counts => (window as any).__TAURI_INTERNALS__.advance(counts), counts)
  }
}

test('a browser alone cannot start a sync', async ({page}) => {
  await page.goto('/')
  await expect(page.getByText('请使用桌面应用')).toBeVisible()
  await expect(page.getByRole('button', {name: /同步/})).toHaveCount(0)
})

test('preview and cancellation never grant trust', async ({page}) => {
  await desktop(page)
  await expect(page.getByText(/relay\.example/).first()).toBeVisible()
  await page.getByRole('button', {name: /查看同步目标/}).click()
  await page.getByRole('button', {name: /取消/}).first().click()
  const calls = await page.evaluate(() => (window as any).calls as string[])
  expect(calls).toContain('preview/')
  expect(calls).toContain('cancel/')
  expect(calls.some(c => c.startsWith('confirm/'))).toBe(false)
})

test('read-only Mac shows the separate opt-in even at minimum size', async ({page}) => {
  await page.setViewportSize({width: 540, height: 480})
  await page.emulateMedia({colorScheme: 'dark'})
  await desktop(page, {mac:true, writable:false, paused:true, status:'readonly'})
  await expect(page.locator('.window-controls')).toHaveCount(0)
  await expect(page.getByRole('button', {name:/允许修改数据/}).first()).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(540)
  expect(await page.evaluate(() => (window as any).calls)).not.toContain('enableWrites/yes')
})

test('initial binding previews totals and reissues consent when changing the archive rule', async ({page}) => {
  await desktop(page,{status:'setup', message:'primary_required', paused:true, primary:'', provider:'openai', providerName:'OpenAI',
    endpoint:'', login:'t***r@example.invalid · 123456', active:'t***r@example.invalid · 123456', source:'current', archives:3})
  await expect(page.getByText('primary_required')).toHaveCount(0)
  await page.getByRole('button', {name:/预览同步设置/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText(/未归档\s*15.*已归档\s*3/)
  await dialog.getByRole('radio',{name:'跟随未归档会话'}).click()
  await dialog.getByRole('button',{name:'绑定并开启自动同步'}).click()
  await expect(dialog).toHaveCount(0)
  expect(await page.evaluate(() => (window as any).calls)).toEqual(['status/','previewBind/','previewBind/follow','confirm/follow'])
})

test('a revoked relay shows named warning and Escape does not reauthorize it', async ({page}) => {
  await desktop(page,{paused:true, trusted:false, status:'paused'})
  await page.getByRole('button', {name:/查看同步目标/}).press('Enter')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('「Acme Relay」')
  await expect(dialog).toContainText('API Key')
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  expect(await page.evaluate(()=>(window as any).calls)).toEqual(['status/','preview/','cancel/'])
})

test('zero-change untrusted target states auto-sync consequence explicitly', async ({page}) => {
  await desktop(page,{trusted:false, status:'waiting', threads:0, archives:0, files:0, rows:0, busy:0})
  await page.getByRole('button',{name:'查看同步目标'}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('信任此目标并开启自动同步？')
  await expect(dialog).toContainText('本次不更改会话。')
  await expect(dialog).toContainText('来自其他账号和工作区的会话也会自动同步')
  await expect(dialog).toContainText('所有项目的未归档会话')
  await expect(dialog.getByRole('button',{name:'信任并开启自动同步'})).toBeEnabled()
  await page.keyboard.press('Escape')
})

test('paused trusted relay displays Codex context-sending boundary', async ({page}) => {
  await desktop(page,{trusted:true, paused:true, status:'paused'})
  await expect(page.locator('.status')).toContainText('通过中转站续聊时，Codex 仍可能将已加载的消息发给中转站。')
})

test('an English configuration error is actionable and never displays the backend code', async ({page}) => {
  await desktop(page,{language:'en',provider:'',providerName:'',primary:'',status:'error',message:'error.cc.unifiedHistory'})
  await expect(page.locator('body')).toContainText('Unify Codex session history')
  await expect(page.locator('body')).not.toContainText('error.cc.unifiedHistory')
  await expect(page.getByRole('button',{name:/Trust and sync|Sync sessions/})).toHaveCount(0)
})

const synced: Partial<WireSnapshot> = {
  status: 'synced', trusted: true, threads: 0, busy: 0, files: 0, rows: 0, provider: 'openai', providerName: 'OpenAI', endpoint: '',
  login:'w***k@example.com · 38ef',source:'current',lastSync:'2026-01-02 14:32:14',
}
const calls = (page:Page) => page.evaluate(() => (window as any).calls as string[])
const nav = (page: Page, name: string) => page.getByRole('navigation').getByRole('button',{name,exact:true}).click()

const lin = {id:'user-M7xA4s · ws-3vB_9X', name:'林晓', email:'xiaolin+work@example.com'}
const mei = {id:'user-Nq68Fd · ws-Lh6R21', name:'梅芷', email:'mei@example.org'}
const official = {...synced,primary:lin.id,login:lin.id,active:lin.id,profiles:[lin]}
const officialTrust = {
  id:'N9f4JxQ2test',
  title:`openai · #N9f4JxQ2 · api.openai.com:443 · ${lin.id} → ${lin.id} · fixed`,
  provider:'openai' as const, providerName:'OpenAI', primary:lin.id, active:lin.id, rule:'fixed' as const, current:false,
}

test('full names and emails replace masked labels on overview, both binding destinations and settings',async ({page})=>{
  await desktop(page,{...official,primary:'',trusted:false,status:'setup',paused:true})
  const account = page.locator('.routes .right')
  await expect(account).toContainText(lin.name)
  await expect(account).toContainText(lin.email)
  await expect(account).not.toContainText(/ws-|user-|\*\*\*/)
  await page.getByRole('button',{name:/预览同步设置/}).click()
  const dialog = page.getByRole('dialog')
  for (const key of ['未归档会话','已归档会话']) {
    const row = dialog.locator('.fact:visible').filter({has:page.getByText(key,{exact:true})})
    await expect(row).toContainText(lin.name)
    await expect(row).toContainText(lin.email)
    await expect(row).not.toContainText(/ws-|user-|\*\*\*/)
  }
  await dialog.getByRole('button',{name:'绑定并开启自动同步'}).click()
  await nav(page,'设置')
  const primary = page.getByRole('button',{name:/主账号/})
  await expect(primary).toContainText(lin.email)
  await primary.click()
  await expect(dialog).toContainText(lin.name)
  await expect(dialog).toContainText(lin.email)
  await expect(dialog.getByRole('button',{name:/预览主账号变更/})).toHaveCount(0)
})

test('workspace changes keep the rebind action even for identical profiles',async ({page})=>{
  const second = {...lin,id:'user-M7xA4s · ws-6uJ3Gh'}
  await desktop(page,{...official,active:second.id,login:second.id,profiles:[lin,second]})
  await nav(page,'设置')
  await page.getByRole('button',{name:/主账号/}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('details,summary')).toHaveCount(0)
  await expect(dialog.getByText(/工作区代号 3vB_9X/)).toBeVisible()
  await expect(dialog).toContainText('6uJ3Gh')
  await expect(dialog.getByRole('button',{name:'预览主账号变更'})).toBeEnabled()
})

test('small English relay preview wraps the endpoint and hides cached accounts',async ({page})=>{
  await page.setViewportSize({width:540,height:480})
  const active = {...mei,name:'Ellis-Wong'.repeat(6),email:'local'.repeat(12)+'@example.net'}
  await desktop(page,{...official,language:'en',provider:'custom',providerName:'Very Long Synthetic Gateway Name',login:'',active:active.id,profiles:[active,lin],
    endpoint:'https://relay.example:8443/team-alpha/openai/v1',trusted:false,status:'waiting',paused:true})
  const rows=page.locator('.routes .row')
  await expect(rows.first()).toContainText('Keep original ownership')
  await expect(rows.first()).toContainText('https://relay.example:8443/team-alpha/openai/v1')
  await expect(rows.last()).toContainText('Keep original ownership')
  await expect(page.locator('.routes')).not.toContainText(lin.email)
  await expect(page.locator('.routes')).not.toContainText(active.email)
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(540)
  await page.locator('.actions button.primary').first().click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).not.toContainText(active.name)
  await expect(dialog).not.toContainText(active.email)
  await expect(dialog).not.toContainText(lin.email)
  expect(await dialog.locator('.dialog-scroll').evaluate(node=>node.scrollWidth<=node.clientWidth+1)).toBe(true)
  await expect(dialog.locator('.dialog-foot button').last()).toBeInViewport()
})

test('trusted destinations show real names, full URLs, host-only fallback, single row menu with keyboard focus return and scoped revoke consequences',async ({page})=>{
  const relayA={
    id:'YwP_zx7ltest',
    title:`custom · #YwP_zx7l · gw.example:8443 · ${lin.id} → ${mei.id} · follow`,
    provider:'custom' as const, providerName:'Team Gateway', endpoint:'https://gw.example:8443/team-a/v1',
    primary:lin.id, active:mei.id, rule:'follow' as const, current:true,
  }
  const relayB={
    id:'SameNameBtest',
    title:`custom · #SameName · gw.example:8443 · ${lin.id} → ${mei.id} · fixed`,
    provider:'custom' as const, providerName:'Team Gateway', endpoint:'https://gw.example:8443/team-b/v1',
    primary:lin.id, active:mei.id, rule:'fixed' as const, current:false,
  }
  const legacy={
    id:'LegacyHostOnly',
    title:`custom · #Legac123 · old.example:443 · ${lin.id} → ${lin.id} · fixed`,
  }
  await desktop(page,{
    ...official, provider:'custom', providerName:'Team Gateway', endpoint:relayA.endpoint,
    active:mei.id, login:mei.id, profiles:[lin,mei], currentTrust:relayA.id,
    trusts:[officialTrust,relayA,relayB,legacy],
  })
  await nav(page,'设置')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  const dialog = page.getByRole('dialog')
  const rows = dialog.locator('.trust-row')
  await expect(dialog.locator('details,summary')).toHaveCount(0)
  await expect(dialog.getByText(/更换 API Key/)).toBeVisible()
  await expect(rows).toHaveCount(4)
  await expect(rows.nth(0)).toContainText('OpenAI')
  await expect(rows.nth(0)).toContainText(lin.email)
  await expect(rows.nth(1)).toContainText('Team Gateway')
  await expect(rows.nth(1)).not.toContainText(mei.email)
  await expect(rows.nth(1)).not.toContainText('主账号')
  await expect(rows.nth(1)).toContainText('https://gw.example:8443/team-a/v1')
  await expect(rows.nth(1)).toContainText('当前')
  await expect(rows.nth(2)).toContainText('https://gw.example:8443/team-b/v1')
  await expect(rows.nth(3)).toContainText('中转站')
  await expect(rows.nth(3)).toContainText('old.example · 完整 API 地址不可用')
  // No synthetic ordinals or internal hashes.
  await expect(dialog).not.toContainText(/ws-|user-|#N9f4JxQ2|#YwP_zx7l|#Legac123|\(2\)|fixed|follow|→/)

  // Each row has only one action button (the … menu), keyboard Escape returns focus.
  // Duplicate headings ("Team Gateway") are disambiguated by their safe API URLs.
  const menuBtn = rows.nth(1).getByRole('button', {name: 'Team Gateway（https://gw.example:8443/team-a/v1）的更多操作'})
  await menuBtn.focus()
  const closedHeight = await dialog.evaluate(element => element.clientHeight)
  await page.keyboard.press('Enter')
  const menu = page.getByRole('menu')
  await expect(menuBtn).toHaveAttribute('title','更多操作')
  await expect(menu.getByRole('menuitem', {name: '撤销信任'})).toBeFocused()
  expect(await dialog.evaluate(element => element.clientHeight)).toBe(closedHeight)
  await page.keyboard.press('Escape')
  await expect(menu).toHaveCount(0)
  await expect(menuBtn).toBeFocused()

  // Non-current revoke states future approval without claiming immediate pause.
  await rows.nth(2).getByRole('button', {name: 'Team Gateway（https://gw.example:8443/team-b/v1）的更多操作'}).click()
  await page.getByRole('menuitem', {name: '撤销信任'}).click()
  await expect(dialog.locator('.trust-revoke-target svg.provider-icon')).toHaveCount(1)
  await expect(dialog.locator('.trust-account')).toHaveCount(0)
  await expect(dialog).toContainText('下次同步到此目标前需要重新确认')
  await expect(dialog).not.toContainText('立即暂停')
  await dialog.getByRole('button', {name: '取消'}).click()

  // Current active target revoke warns about immediate pause.
  await menuBtn.click()
  await page.getByRole('menuitem', {name: '撤销信任'}).click()
  await expect(dialog).toContainText('撤销这个同步目标的信任？')
  await expect(dialog).toContainText('撤销后将立即暂停自动同步')
  await dialog.getByRole('button', {name: '撤销信任'}).click()
  expect(await calls(page)).toEqual(['status/','revoke/'+relayA.id])
})

test('automatic scan lists only matches, keeps duplicate names distinct and hides raw ids',async ({page})=>{
  const first={id:'01910226-7fa4-7aa2-a852-17812ea353b5',title:'整理发布说明',project:'Suisei',updatedAt:1798059655000,archived:false,hits:2}
  const next={...first,id:'01910227-f93e-7253-aab6-330eafbaec5c'}
  const empty={...first,id:'01910228-a126-7368-a60b-585d858742fa',title:'',project:'Demo',archived:true}
  await desktop(page,{...official,scanChecked:387,sessions:[first,next,empty]})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('未命名会话')
  await expect(dialog).toContainText('已归档')
  await expect(dialog).not.toContainText(/0191022/)
  await expect(dialog).toContainText('已检查 387 个会话，3 个可修复。')
  await expect(dialog.getByRole('radio')).toHaveCount(0)
  const choices=dialog.getByRole('checkbox',{name:/整理发布说明/})
  await expect(choices).toHaveCount(2)
  await expect(dialog).toContainText('2 处待修复')
  await expect(choices.nth(1)).toHaveAccessibleName(/第 2 项/)
  expect(await calls(page)).toEqual(['status/','sessions/'])
  await choices.nth(1).press('Space')
  await expect(choices.nth(1)).toBeChecked()
  await expect(choices.first()).not.toBeChecked()
  await dialog.getByRole('button',{name:'修复所选（1）'}).click()
  await expect(dialog).toContainText('整理发布说明')
  await expect(dialog).toContainText('第 2 项')
  await expect(dialog).toContainText('Suisei')
  await expect(dialog).not.toContainText(next.id)
  await dialog.getByRole('button',{name:'修复 1 个会话'}).click()
  await expect(dialog.getByRole('checkbox')).toHaveCount(2)
  // Toast must be suppressed while rescan dialog displays the repair receipt.
  await expect(page.locator('#toast')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/'+JSON.stringify([next.id]),'repair/once','sessions/'])
})

const repairHits=[
  {id:'alpha',title:'会话甲',hits:2},
  {id:'beta',title:'会话乙',hits:4},
  {id:'gamma',title:'会话丙',hits:1,archived:true},
]
test('scan, confirmed repair and automatic rescan report independent session counts', async ({page}) => {
  await desktop(page, {...official, scanChecked: 12, sessions: repairHits})
  const advance = await holdRepairSteps(page)
  await nav(page, '诊断工具')
  await page.getByRole('button', {name:/会话修复/}).click()
  const dialog = page.getByRole('dialog')
  const progress = dialog.getByRole('progressbar')
  await expect(progress).toBeVisible()
  await advance([0, 12])
  await expect(dialog).toContainText('0 / 12')
  await advance([5, 12])
  await expect(dialog).toContainText('5 / 12')
  await expect(dialog.getByRole('checkbox')).toHaveCount(0)
  await advance([12, 12])
  await advance(null)
  await dialog.getByRole('button', {name:'修复全部（3）'}).click()
  await expect(progress).toHaveCount(0)
  await dialog.getByRole('button', {name:'修复 3 个会话'}).click()
  await expect(progress).toBeVisible()
  await expect(dialog).toContainText('0 / 3')
  await advance([1, 3])
  await expect(dialog).toContainText('1 / 3')
  await page.keyboard.press('Escape')
  await expect(dialog.getByRole('button').and(page.locator(':enabled'))).toHaveCount(0)
  await advance([3, 3])
  await expect(dialog).toContainText('3 / 3')
  await advance(null)
  await advance([9, 12])
  await expect(dialog).toContainText('9 / 12')
  await expect(dialog).toContainText(/已修复\s*3\s*个会话/)
  await advance(null)
  await expect(dialog).toContainText('未发现可修复的无效引用。')
  await expect(progress).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/', 'sessions/', 'previewRepair/["alpha","beta","gamma"]', 'repair/once', 'sessions/'])
})

test('a failed automatic rescan keeps the repair receipt and states rescan did not complete', async ({page}) => {
  await desktop(page, {...official, scanChecked:8, sessions:repairHits})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button',{name:'修复全部（3）'}).click()
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__
    const invoke = api.invoke
    api.invoke = async (cmd: string, args: any) => {
      const result = await invoke(cmd, args)
      if (args?.action === 'sessions') throw 'plan_failed'
      return result
    }
  })
  await dialog.getByRole('button',{name:'修复 3 个会话'}).click()
  await expect(dialog.getByRole('alert')).toContainText('复查失败。请关闭后重新打开「会话修复」复查，无需重复修复。')
  await expect(dialog).toContainText(/已修复\s*3\s*个会话/)
  await expect(dialog.getByRole('checkbox')).toHaveCount(0)
  await expect(dialog.getByRole('progressbar')).toHaveCount(0)
  await expect(dialog).not.toContainText('未发现可修复的无效引用。')
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["alpha","beta","gamma"]','repair/once','sessions/'])
})

test('a rejected repair clears its progress without claiming success or rescanning', async ({page}) => {
  await desktop(page, {...official, scanChecked:8, sessions:repairHits})
  await nav(page, '诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button',{name:'修复全部（3）'}).click()
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__
    const invoke = api.invoke
    api.invoke = async (cmd: string, args: any) => {
      if (args?.action === 'repair') {
        api.runCallback(args.progress.id, {index:0, message:[1,3]})
        throw 'preview_changed'
      }
      return invoke(cmd, args)
    }
  })
  await dialog.getByRole('button',{name:'修复 3 个会话'}).click()
  await expect(dialog).toHaveCount(0)
  await expect(page.getByRole('alert')).toBeVisible()
  await expect(page.getByRole('progressbar')).toHaveCount(0)
  await expect(page.locator('body')).not.toContainText('已修复')
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["alpha","beta","gamma"]','cancel/'])
})

test('checkboxes toggle without IPC, then only the checked batch is confirmed once',async ({page})=>{
  await desktop(page,{...official,scanChecked:9,sessions:repairHits})
  await nav(page,'诊断工具')
  const open=page.getByRole('button',{name:/会话修复/})
  await open.click()
  const dialog=page.getByRole('dialog')
  const checkboxes=dialog.getByRole('checkbox')
  await expect(checkboxes).toHaveCount(3)
  await expect(checkboxes.first()).not.toBeChecked()
  for(const title of ['会话丙','会话乙','会话甲','会话乙']) await dialog.getByText(title,{exact:true}).click()
  await expect(checkboxes.first()).toBeChecked()
  await expect(checkboxes.nth(1)).not.toBeChecked()
  await expect(checkboxes.last()).toBeChecked()
  expect(await calls(page)).toEqual(['status/','sessions/'])
  await dialog.getByRole('button',{name:'修复所选（2）'}).click()
  const confirm=dialog.getByRole('button',{name:'修复 2 个会话',exact:true})
  await expect(confirm).toBeEnabled()
  await expect(dialog).toContainText('会话甲')
  await expect(dialog).toContainText('会话丙')
  await expect(dialog).not.toContainText('会话乙')
  await expect(dialog).toContainText('已归档')
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["alpha","gamma"]'])
  await confirm.click()
  await expect(dialog).toContainText(/已修复\s*2\s*个会话/)
  await expect(dialog).toContainText('复查发现 1 个会话可修复。')
  await expect(dialog.getByRole('checkbox',{name:/会话乙/})).not.toBeChecked()
  await expect(dialog.getByRole('checkbox')).toHaveCount(1)
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["alpha","gamma"]','repair/once','sessions/'])
})

test('repair all includes only scanned matches, allows cancellation and asks for fresh confirmation',async ({page})=>{
  await desktop(page,{...official,scanChecked:23,scanBusy:2,scanFailed:1,sessions:repairHits})
  await nav(page,'诊断工具')
  const open=page.getByRole('button',{name:/会话修复/})
  const dialog=page.getByRole('dialog')
  const all=dialog.getByRole('button',{name:'修复列表中全部（3）'})
  const confirm=dialog.getByRole('button',{name:'修复 3 个会话',exact:true})
  const ids='previewRepair/["alpha","beta","gamma"]'
  await open.click()
  await expect(dialog).toContainText('跳过 2 个使用中的会话、1 个无法读取的会话。')
  await expect(dialog).toContainText('检查读取权限，等会话空闲后重新扫描')
  await all.click()
  await expect(confirm).toBeEnabled()
  for(const item of repairHits) await expect(dialog).toContainText(item.title)
  await expect(dialog).toContainText('将修复 3 个会话中的 7 处无效引用。')
  expect(await calls(page)).toEqual(['status/','sessions/',ids])
  await page.keyboard.press('Escape')
  await expect(dialog.getByRole('checkbox')).toHaveCount(3)
  expect(await calls(page)).toEqual(['status/','sessions/',ids,'cancel/','sessions/'])
  await dialog.getByText('会话乙',{exact:true}).click()
  await all.click()
  await confirm.click()
  await expect(dialog).toContainText('已检查的 23 个会话中未发现可修复的无效引用。')
  await expect(dialog.getByRole('checkbox')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','sessions/',ids,'cancel/','sessions/',ids,'repair/once','sessions/'])
})

test('English repair all previews a long list beyond the single command limit in a narrow window',async ({page})=>{
  await page.setViewportSize({width:540,height:480})
  await page.emulateMedia({colorScheme:'dark'})
  const sessions=Array.from({length:240},(_,i)=>({id:'00000000-0000-4000-8000-'+String(i).padStart(12,'0'),title:'Report '+i,hits:1}))
  await desktop(page,{...official,language:'en',scanChecked:253,sessions})
  await page.locator('#menuToggle').click()
  await nav(page,'Diagnostics')
  await page.getByRole('button',{name:/Session repair/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog.getByRole('checkbox')).toHaveCount(240)
  await dialog.getByText('Report 0',{exact:true}).click()
  await expect(dialog.getByRole('button',{name:'Repair selected (1)'})).toBeInViewport()
  const all=dialog.getByRole('button',{name:'Repair all (240)'})
  await expect(all).toBeInViewport()
  await all.click()
  await expect(dialog.getByText('Report 239',{exact:true})).toHaveCount(1)
  await expect(dialog.getByRole('button',{name:'Repair 240 sessions',exact:true})).toBeInViewport()
  expect(await dialog.evaluate(n=>n.scrollWidth<=n.clientWidth)).toBe(true)
  const payload=JSON.stringify(sessions.map(item=>item.id))
  expect(payload.length).toBeGreaterThan(8192)
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/'+payload])
  await page.keyboard.press('Escape')
  await expect(dialog.getByRole('checkbox')).toHaveCount(240)
  await expect(dialog.getByRole('checkbox').first()).toBeChecked()
  await expect(dialog.getByRole('checkbox').last()).not.toBeChecked()
  expect(await calls(page)).not.toContain('repair/once')
})

test('opening repair scans once and a clean result never offers a write',async ({page})=>{
  await desktop(page,{...official,scanChecked:219})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('219')
  await expect(dialog).toContainText('未发现可修复的无效引用。')
  await expect(dialog.getByRole('button')).toHaveCount(1)
  await dialog.getByRole('button',{name:'关闭'}).click()
  expect(await calls(page)).toEqual(['status/','sessions/'])
})

test('partial and all-skipped scans never claim zero-match success',async ({page})=>{
  await desktop(page,{...official,language:'en',scanChecked:24,scanBusy:2,scanFailed:1})
  await nav(page,'Diagnostics')
  await page.getByRole('button',{name:/Session repair/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('No invalid references found in the 24 sessions checked.')
  await expect(dialog).toContainText(/2 sessions in use/)
  await expect(dialog).toContainText(/1 unreadable session/)
  await expect(dialog).not.toContainText('No invalid references found.')
  await page.keyboard.press('Escape')

  await desktop(page,{...official,language:'zh',scanChecked:0,scanBusy:2,scanFailed:0})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  await expect(dialog).toContainText('未完成任何会话的检查。')
  await expect(dialog).not.toContainText('未发现可修复的无效引用。')
})

test('Escape stops an in-flight scan and its delayed result cannot reopen the dialog',async ({page})=>{
  await desktop(page,{...official,scanChecked:1,sessions:[{id:'old',title:'过时结果',hits:3}]})
  await nav(page,'诊断工具')
  await page.evaluate(()=>{
    const api=(window as any).__TAURI_INTERNALS__
    const send=api.invoke
    let finish: () => void
    const wait=new Promise<void>(resolve=>{finish=resolve})
    api.invoke=async (cmd:string,args:any)=>{
      const result=await send(cmd,args)
      if(args?.action==='sessions') await wait
      if(args?.action==='cancelScan') finish()
      return result
    }
  })
  const open=page.getByRole('button',{name:/会话修复/})
  await open.click()
  await expect(page.getByRole('dialog')).toContainText(/正在.*扫描/)
  await page.keyboard.press('Escape')
  await expect(open).toBeEnabled()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByText('过时结果')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','sessions/','cancelScan/'])
})

test('a scan failure hides old results and a new scan can retry safely', async ({page})=>{
  await desktop(page,{...official,scanChecked:7,sessions:[{id:'valid',title:'合成会话',hits:2}]})
  await nav(page,'诊断工具')
  const open=page.getByRole('button',{name:/会话修复/})
  const dialog=page.getByRole('dialog')
  await open.click()
  await expect(dialog).toContainText('合成会话')
  await page.keyboard.press('Escape')
  await page.evaluate(()=>{
    const api=(window as any).__TAURI_INTERNALS__
    const send=api.invoke
    api.invoke=async (cmd:string,args:any)=>{
      if (args?.action==='sessions') {api.invoke=send; throw 'plan_failed'}
      return send(cmd,args)
    }
  })
  await open.click()
  await expect(dialog.getByRole('alert')).toContainText('扫描未完成。请关闭并重新打开「会话修复」。')
  await expect(dialog).not.toContainText('合成会话')
  await page.keyboard.press('Escape')
  await open.click()
  await expect(dialog).toContainText('合成会话')
  expect(await calls(page)).toEqual(['status/','sessions/','sessions/'])
})

test('a match that went away is read-only and leaves no warning in the trust dialog',async ({page})=>{
  await desktop(page,{...official,scanChecked:1,sessions:[{id:'clean',title:'无需修复',hits:1}],trusts:[officialTrust]})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog=page.getByRole('dialog')
  await dialog.getByRole('button',{name:'修复全部（1）'}).click()
  await expect(dialog).toContainText('所选会话中没有可修复的记录。')
  await expect(dialog.getByRole('button',{name:/修复 1/})).toHaveCount(0)
  await dialog.getByRole('button',{name:'关闭',exact:true}).click()
  await nav(page,'设置')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  await expect(page.getByRole('alert')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["clean"]','cancel/'])
})

async function choose(page: Page, field: string, option: string) {
  await page.getByRole('combobox',{name:field,exact:true}).click()
  await page.getByRole('option',{name:option,exact:true}).click()
}

test('production has five destinations, one navigation landmark and no duplicate overview controls',async ({page})=>{
  await page.setViewportSize({width:1180,height:774})
  await desktop(page,synced)
  await expect(page.getByRole('navigation',{name:'主导航'})).toHaveCount(1)
  await expect(page.locator('#sidebar')).not.toHaveAttribute('aria-label',/.+/)
  await expect(page.getByRole('navigation').getByRole('button')).toHaveCount(5)
  await expect(page.getByText('演示场景')).toHaveCount(0)
  await expect(page.locator('#content button')).toHaveCount(2)
  await expect(page.locator('.routes button, .routes [role=combobox]')).toHaveCount(0)
  await page.getByRole('button',{name:'暂停自动同步'}).click()
  await page.getByRole('button',{name:'恢复自动同步'}).click()
  await page.getByRole('button',{name:'检查变更'}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('无需同步')
  await expect(dialog.locator('.impact')).toHaveCount(0)
  await expect(dialog.getByRole('button')).toHaveCount(1)
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','pause/','resume/','preview/','cancel/'])
})

test('a live target change disables the previous confirmation until cancellation',async ({page})=>{
  await desktop(page)
  await page.getByRole('button',{name:'查看同步目标'}).click()
  const modal=page.getByRole('dialog')
  await expect(modal.getByRole('button',{name:'信任并同步'})).toBeEnabled()
  await page.evaluate(()=>(window as any).pushSnapshot({endpoint:'https://new.example/v1'}))
  await expect(modal.getByRole('button',{name:'信任并同步'})).toBeDisabled()
  await expect(modal).toContainText('https://relay.example/v1')
  await expect(modal).not.toContainText('new.example')
  await modal.getByRole('button',{name:'取消'}).click()
  expect(await calls(page)).toEqual(['status/','preview/','cancel/'])
})

test('sync checks the whole index and writes only available sessions with real progress',async ({page})=>{
  await desktop(page,{...official,status:'waiting',threads:5,busy:1,files:4,busyTitles:['整理产品清单']})
  const advance = await holdRepairSteps(page)
  await expect(page.locator('.status')).toContainText('1 个会话等待同步')
  await expect(page.locator('.status')).toContainText('「整理产品清单」')
  await page.getByRole('button',{name:'检查变更'}).click()
  await advance([3,7])
  const progress = page.getByRole('progressbar')
  await expect(progress).toHaveAccessibleName('正在检查会话')
  await expect(progress).toContainText('已检查 3 / 7 个会话')
  await advance(null)
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('本次可同步 4 个，另有 1 个会话等待空闲')
  await expect(dialog).toContainText('「整理产品清单」')
  await dialog.getByRole('button',{name:'同步会话'}).click()
  await expect(progress).toContainText('本次同步 0 / 4 个会话')
  await advance([2,4])
  await advance([1,4])
  await advance([3,5])
  await advance([5,4])
  await expect(progress).toHaveAccessibleName('正在同步会话')
  await expect(progress).toContainText('本次同步 2 / 4 个会话')
  await expect(dialog.getByRole('button',{name:'同步会话'})).toHaveCount(0)
  await advance(null)
  await expect(progress).toHaveCount(0)
  await expect(dialog).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','preview/','confirm/once'])
})

test('background sync counts stop at the final snapshot and ignore late events',async ({page})=>{
  await desktop(page,official)
  await expect(page.getByRole('button',{name:'检查变更'})).toBeVisible()
  await page.evaluate(()=>{
    const api=window as any
    api.pushSnapshot({status:'working',threads:6,busy:1})
    api.pushProgress([2,5])
    api.pushProgress([0,5])
    api.pushProgress([4,6])
  })
  const bar=page.getByRole('progressbar')
  await expect(bar).toContainText('本次同步 2 / 5 个会话')
  await expect(bar).toHaveAttribute('aria-valuenow','2')
  await page.evaluate(()=>{
    const api=window as any
    api.pushSnapshot({status:'synced'})
    api.pushProgress([5,5])
  })
  await expect(bar).toHaveCount(0)
  await expect(page.getByRole('button',{name:'检查变更'})).toBeEnabled()
})

test('an unverifiable new route removes the old official account and shows one error',async ({page})=>{
  await desktop(page,official)
  await expect(page.locator('.provider')).toContainText('OpenAI')
  await page.evaluate(()=>{
    const api=(window as any).__TAURI_INTERNALS__
    const invoke = api.invoke
    api.invoke = async (cmd:string,args:any)=>{
      if(args?.action==='preview') throw 'error.routing.failover'
      return invoke(cmd,args)
    }
  })
  await page.getByRole('button',{name:'检查变更'}).click()
  await expect(page.getByText(/无法确认直连/)).toHaveCount(1)
  await expect(page.locator('.provider')).not.toContainText('OpenAI')
  await expect(page.locator('.routes')).toHaveCount(0)
  await page.getByRole('button',{name:'刷新状态'}).click()
  await expect(page.locator('.provider')).toContainText('OpenAI')
  await expect(page.getByRole('alert')).toHaveCount(0)
})

test('all four recovery states display accurate titles, actions and pause reminders',async ({page})=>{
  for (const [kind, title, button, hasWrite] of [
    ['before', '检查中断情况', '结束检查', true],
    ['after', '检查中断情况', '保留更改并结束检查', true],
    ['mixed', '撤销上次未完成的更新？', '撤销上次更新', true],
    ['conflict', '暂时无法安全恢复', '关闭', false],
  ] as const) {
    await desktop(page,{...synced,status:'recovery',paused:true,files:2,rows:3,backup:{...emptySnapshot.backup,recovery:kind,token:kind==='conflict'?'':'tok',bytes:4096}})
    await page.getByRole('button',{name:kind==='conflict'?'查看恢复详情':'检查中断情况'}).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText(title)
    await expect(dialog).not.toContainText('备份总大小')
    if (kind === 'conflict') await expect(dialog.locator('.facts')).toHaveCount(0)
    else await expect(dialog.locator('.facts')).toContainText('索引记录')
    if (hasWrite) {
      await expect(dialog).toContainText('处理后，自动同步将暂停。')
      await expect(dialog.getByRole('button',{name:button,exact:true})).toBeEnabled()
    } else {
      await expect(dialog.getByRole('button')).toHaveCount(1)
      await expect(dialog.getByRole('button',{name:'关闭',exact:true})).toBeVisible()
    }
    await page.keyboard.press('Escape')
  }
  await nav(page,'备份管理')
  await expect(page.getByRole('combobox',{name:'保留期限'})).toBeDisabled()
  await expect(page.getByRole('combobox',{name:'保留数量'})).toBeDisabled()
  await nav(page,'诊断工具')
  await expect(page.getByRole('button',{name:/会话修复/})).toBeDisabled()
  expect((await calls(page)).some(c=>c.startsWith('recover/')||c.startsWith('repair/'))).toBe(false)
})

test('history and cleanup preview consume real snapshot metadata and show rule states clearly',async ({page})=>{
  const backup={...emptySnapshot.backup,completedCount:2,bytes:8192,free:12345678900,entries:[
    {id:'1'.repeat(32),completed:1767364321000,files:7,rows:19,bytes:6144},{id:'2'.repeat(32),completed:1767364001000,files:2,rows:6,bytes:2048},
  ]}
  await desktop(page,{...synced,backup})
  await nav(page,'同步记录')
  await expect(page.locator('#content button')).toHaveCount(2)
  await expect(page.locator('#content button').first().locator('time')).toHaveText(/\d+:\d+/)
  await expect(page.locator('#content button').first()).not.toContainText('索引记录')
  await page.locator('#content button').first().click()
  await expect(page.getByRole('dialog')).toContainText('记录详情')
  await expect(page.getByRole('dialog')).toContainText('19')
  await expect(page.getByRole('dialog')).toContainText('备份大小')
  await expect(page.getByRole('dialog')).toContainText('6 KB')
  await page.keyboard.press('Escape')
  await nav(page,'备份管理')
  await expect(page.getByText('已关闭自动清理。')).toBeVisible()
  await expect(page.getByText('已完成的备份（2 份）')).toBeVisible()
  await expect(page.getByText('已保护',{exact:true})).toBeVisible()
  await expect(page.locator('.files li')).toHaveCount(2)
  await choose(page,'保留期限','30 天')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('立即删除 1 份备份？')
  await expect(dialog).toContainText('对应的同步记录也会删除')
  await dialog.getByRole('button',{name:'取消'}).click()
  await expect(page.getByRole('combobox',{name:'保留期限'})).toHaveText('不限天数')
  await choose(page,'保留期限','7 天')
  await dialog.getByRole('button',{name:'保存并删除 1 份备份'}).click()
  await expect(page.getByRole('combobox',{name:'保留期限'})).toHaveText('7 天')
  await expect(page.locator('#content').getByText('自动删除超过 7 天的备份。')).toBeVisible()
  expect(await calls(page)).toEqual(['status/','previewRetention/30','cancel/','previewRetention/7','retention/once'])
})

test('backup count, same-minute disambiguated labels, reveal and deletion protect the newest',async ({page})=>{
  const old = 'b'.repeat(32)
  await desktop(page,{...official,retention:30,backup:{...emptySnapshot.backup,free:12000000000,bytes:8192,completedCount:2,entries:[
    {id:'a'.repeat(32),completed:1767364355000,files:7,rows:19,bytes:6144},
    {id:old,completed:1767364321000,files:2,rows:6,bytes:2048},
  ]}})
  await nav(page,'备份管理')
  await expect(page.getByText('自动删除超过 30 天的备份。')).toBeVisible()
  const menu=page.getByRole('combobox',{name:'保留数量'})
  await expect(menu).toHaveText('不限份数')
  await menu.click()
  await expect(page.getByRole('option')).toHaveText(['不限份数','1 份','3 份','5 份','10 份','20 份','50 份','100 份'])
  await page.getByRole('option',{name:'5 份',exact:true}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('30 天')
  await expect(dialog).toContainText('5 份')
  await dialog.getByRole('button',{name:'取消'}).click()
  await expect(menu).toHaveText('不限份数')
  await choose(page,'保留数量','3 份')
  await dialog.getByRole('button',{name:'保存并删除 1 份备份'}).click()
  await expect(menu).toHaveText('3 份')
  await expect(page.getByRole('combobox',{name:'保留期限'})).toHaveText('30 天')
  await expect(page.locator('#content').getByText('超过 30 天或排在最近 3 份之外的备份将被删除。')).toBeVisible()

  const rows=page.locator('.files li')
  await expect(rows.first().getByRole('button',{name:/删除.*的备份/})).toBeDisabled()
  const revealFirst = await rows.first().getByRole('button',{name:/在文件资源管理器中显示/}).getAttribute('aria-label')
  const revealLast = await rows.last().getByRole('button',{name:/在文件资源管理器中显示/}).getAttribute('aria-label')
  expect(revealFirst).not.toBe(revealLast)
  await rows.last().getByRole('button',{name:/在文件资源管理器中显示/}).click()
  const remove=rows.last().getByRole('button',{name:/删除.*的备份/})
  await remove.click()
  await expect(dialog).toContainText('2 KB')
  await expect(dialog).toContainText('删除后无法撤销。')
  await dialog.getByRole('button',{name:'取消'}).click()
  await expect(rows).toHaveCount(2)
  await remove.click()
  await dialog.getByRole('button',{name:'删除备份'}).click()
  await expect(rows).toHaveCount(1)
  await expect(rows).toContainText('6 KB')
  expect(await calls(page)).toEqual(['status/','previewRetentionCount/5','cancel/','previewRetentionCount/3','retention/once',
    'revealBackup/'+old,'previewDeleteBackup/'+old,'cancel/','previewDeleteBackup/'+old,'deleteBackup/once'])
})

test('colliding backup times identify the same item in history, actions and deletion review',async ({page})=>{
  const entries=[1767364415000,1767364345800,1767364345150,1767364345150].map((completed,i)=>({
    id:String(i).repeat(32),completed,files:3,rows:3,bytes:i ? 2_100_000+i*10240 : 2048,
  }))
  await desktop(page,{...official,backup:{...emptySnapshot.backup,entries,completedCount:entries.length}})
  await nav(page,'同步记录')
  const history=page.locator('.history .row')
  const times=await history.locator('time').allTextContents()
  expect(times[0]).toMatch(/^\d\d:\d\d$/)
  expect(times.slice(1)).toEqual([expect.stringMatching(/:25\.800$/),
    expect.stringMatching(/:25\.150 · 第 1 项$/),expect.stringMatching(/:25\.150 · 第 2 项$/)])
  const edges=await history.locator('.grow + .right').evaluateAll(cells=>cells.map(el=>el.getBoundingClientRect().right))
  expect(Math.max(...edges)-Math.min(...edges)).toBeLessThanOrEqual(1)
  const dialog=page.getByRole('dialog')
  for (let i=1;i<entries.length;i++) {
    await history.nth(i).click()
    await expect(dialog.locator('dd').first()).toContainText(times[i])
    await page.keyboard.press('Escape')
  }
  await nav(page,'备份管理')
  const backups=page.locator('.files li')
  await expect(backups.first().getByRole('button').last()).toBeDisabled()
  for (let i=1;i<entries.length;i++) {
    const row=backups.nth(i), actions=row.getByRole('button')
    const label=await row.locator('time').innerText()
    expect(label).toContain(times[i])
    expect(await actions.first().getAttribute('aria-label')).toContain(label)
    expect(await actions.last().getAttribute('aria-label')).toContain(label)
    await actions.last().click()
    await expect(dialog.locator('dd').first()).toHaveText(label)
    await page.keyboard.press('Escape')
  }
  expect(await calls(page)).toEqual(['status/',...entries.slice(1).flatMap(entry=>['previewDeleteBackup/'+entry.id,'cancel/'])])
})

test('history buttons distinguish identical times on different dates without lengthening the visible clock',async ({page})=>{
  const entries=[1,2].map(i=>({
    id:String(i).repeat(32),completed:1767364345150-i*86_400_000,files:3,rows:3,bytes:2_097_152,
  }))
  await desktop(page,{...official,backup:{...emptySnapshot.backup,entries,completedCount:entries.length}})
  await nav(page,'同步记录')
  const days=await page.locator('.history h2').allTextContents()
  const rows=page.locator('.history .row')
  const clock=await rows.first().locator('time').innerText()
  expect(clock).toMatch(/^\d\d:\d\d$/)
  expect(new Set(days).size).toBe(2)
  for (let i=0;i<2;i++) {
    await expect(rows.nth(i).locator('time')).toHaveText(clock)
    await expect(rows.nth(i)).toHaveAccessibleName(`${days[i]} ${clock} 会话文件 3 2 MB`)
  }
})

test('macOS backup reveal uses Finder wording',async ({page})=>{
  const old = 'b'.repeat(32)
  await desktop(page,{...official,mac:true,language:'en',backup:{...emptySnapshot.backup,free:12000000000,bytes:1,completedCount:1,entries:[
    {id:old,completed:1767364321000,files:1,rows:1,bytes:1},
  ]}})
  await nav(page,'Backups')
  await expect(page.locator('.files')).toContainText('1 byte')
  await expect(page.getByRole('button',{name:/Show backup from .* in Finder/})).toBeVisible()
})

test('relay keeps session ownership even with a primary account and cached identity',async ({page})=>{
  await desktop(page,{...official,login:'',active:'',source:'',status:'error',provider:'',providerName:''})
  const route = page.locator('.routes .row').first()
  await expect(page.locator('.status h1')).toContainText('同步遇到问题')
  await expect(route).toHaveCount(0)
  await page.evaluate(()=>(window as any).pushSnapshot({provider:'custom',providerName:'Fallback GW',status:'waiting'}))
  await expect(route).toContainText('保留原有归属')
  await expect(route).not.toContainText(lin.email)
  await page.evaluate(id=>(window as any).pushSnapshot({provider:'custom',providerName:'Fallback GW',status:'waiting',active:id,login:id}),lin.id)
  await expect(route).toContainText('保留原有归属')
  await expect(route).not.toContainText(lin.email)
})

test('archive settings wait for approval and trust revocation is explicit',async ({page})=>{
  await desktop(page,{...synced,trusts:[{id:'trusted',title:'My workspace'}]})
  await nav(page,'设置')
  const rule = page.getByRole('combobox',{name:'已归档会话'})
  await choose(page,'已归档会话','跟随未归档会话')
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button',{name:'取消'}).click()
  await expect(rule).toHaveText('固定到主账号')
  await choose(page,'已归档会话','跟随未归档会话')
  await dialog.getByRole('button',{name:'应用规则'}).click()
  await expect(rule).toHaveText('跟随未归档会话')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  await dialog.getByRole('button',{name:'My workspace 的更多操作'}).click()
  await page.getByRole('menuitem',{name:'撤销信任'}).click()
  await dialog.getByRole('button',{name:'取消'}).click()
  expect(await calls(page)).not.toContain('revoke/trusted')
  await dialog.getByRole('button',{name:'My workspace 的更多操作'}).click()
  await page.getByRole('menuitem',{name:'撤销信任'}).click()
  await dialog.getByRole('button',{name:'撤销信任'}).click()
  await expect(dialog).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/','previewRule/follow','cancel/','previewRule/follow','confirm/once','revoke/trusted'])
})

test('diagnostics preserve the selected session when the repair preview clears candidates',async ({page})=>{
  await desktop(page,{...synced,paused:true,status:'paused',scanChecked:6,sessions:[{id:'demo-id',title:'Local sample',hits:2}]})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button',{name:'修复全部（1）'}).click()
  await expect(dialog).toContainText('Local sample')
  await expect(dialog).not.toContainText('demo-id')
  await dialog.getByRole('button',{name:'修复 1 个会话'}).click()
  await expect(dialog).toContainText('未发现可修复的无效引用。')
  await dialog.getByRole('button',{name:'关闭'}).click()
  await nav(page,'同步概览')
  await expect(page.getByRole('button',{name:'恢复自动同步'})).toBeVisible()
  expect(await calls(page)).toEqual(['status/','sessions/','previewRepair/["demo-id"]','repair/once','sessions/'])
})

test('the twin comet sidebar mark follows the system theme',async ({page})=>{
  await page.emulateMedia({colorScheme:'light'})
  await desktop(page,synced)
  const mark=page.locator('svg.logomark')
  await expect(mark).toBeVisible()
  await expect(mark).toHaveCSS('color','rgb(25, 134, 117)')
  expect(await mark.evaluate(node=>(node as SVGGraphicsElement).getBBox().width)).toBeGreaterThan(40)
  await page.emulateMedia({colorScheme:'dark'})
  await expect(mark).toHaveCSS('color','rgb(105, 199, 178)')
})

test('compact drawer, theme and language work independently of sync',async ({page})=>{
  await page.setViewportSize({width:540,height:500})
  await desktop(page,synced)
  await page.locator('#menuToggle').click()
  await page.keyboard.press('Escape')
  await expect(page.locator('#menuToggle')).toBeFocused()
  await page.keyboard.press('Enter')
  await nav(page,'设置')
  await choose(page,'外观','深色')
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
  await choose(page,'界面语言','English')
  await expect(page.getByRole('heading',{name:'Settings',exact:true})).toBeVisible()
  await page.getByRole('switch').click()
  await expect(page.getByRole('switch')).toBeChecked()
  expect(await calls(page)).toEqual(['status/','language/en','autostart/true'])
  await page.reload()
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
})

test('low storage has one visible warning across pages',async ({page})=>{
  await desktop(page,{...synced,backup:{...emptySnapshot.backup,free:1024}})
  const warning=page.getByText(/可用空间不足 1 GB/)
  await expect(warning).toBeVisible()
  await nav(page,'备份管理')
  await expect(warning).toHaveCount(1)
  await expect(page.getByText(/可用空间（各磁盘最小值）/)).toBeVisible()
})

test('a legacy backup folder blocks cleanup and explains the required migration', async ({page}) => {
  await desktop(page, {...synced, status: 'error', message: 'backup_migration_required',
    backup: {...emptySnapshot.backup, error: 'backup_migration_required'}})
  await nav(page, '备份管理')
  await expect(page.getByText(/旧目录里还有备份/).first()).toBeVisible()
  await expect(page.getByRole('combobox', {name:'保留数量'})).toHaveCount(0)
  await expect(page.getByText(/已完成的备份（0 份）/)).toHaveCount(0)
})

test('a shared relay shows name in title bar and full URL in overview and consent screen',async ({page})=>{
  await desktop(page,{followArchived:true})
  await expect(page.locator('.provider')).toContainText('Acme Relay')
  await expect(page.locator('.provider')).not.toContainText('https://')
  await expect(page.locator('.routes').getByText('https://relay.example/v1')).toHaveCount(2)
  await page.getByRole('button',{name:'查看同步目标'}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('https://relay.example/v1')
  await expect(dialog).toContainText('「Acme Relay」')
})

test('title bar navigation reflects the page trail without sending sync requests',async ({page})=>{
  await desktop(page,synced)
  const bar = page.locator('.titlebar')
  const back = bar.getByRole('button',{name:'后退'})
  const next = bar.getByRole('button',{name:'前进'})
  await expect(back).toBeDisabled()
  await expect(next).toBeDisabled()
  await expect(page.locator('#menuToggle')).toHaveAttribute('aria-expanded','true')
  await page.locator('#menuToggle').click()
  await expect(page.locator('#menuToggle')).toHaveAttribute('aria-expanded','false')
  await nav(page,'设置')
  await nav(page,'同步记录')
  await back.click()
  await expect(page.getByRole('heading',{level:1})).toHaveText('设置')
  await next.click()
  await expect(page.getByRole('heading',{level:1})).toHaveText('同步记录')
  await back.click()
  await nav(page,'诊断工具')
  await expect(next).toBeDisabled()
  await back.click()
  await back.click()
  await expect(back).toBeDisabled()
  await expect(page.getByRole('heading',{level:1})).toHaveText('会话已同步')
  expect(await calls(page)).toEqual(['status/'])
})

test('desktop suppresses browser menus in the main window and preview dialog', async ({page}) => {
  await desktop(page)
  const menuBlocked = () => page.evaluate(() => {
    const event = new MouseEvent('contextmenu', {bubbles: true, cancelable: true})
    const target = document.querySelector('dialog[open]') ?? document.body
    target.dispatchEvent(event)
    return event.defaultPrevented
  })
  expect(await menuBlocked()).toBe(true)
  await page.getByRole('button', {name: /查看同步目标/}).click()
  await expect(page.getByRole('dialog')).toBeVisible()
  expect(await menuBlocked()).toBe(true)
})

test('Windows caption controls use the native window and close request',async ({page})=>{
  await desktop(page,synced)
  const bar = page.locator('.titlebar')
  await expect(bar).toHaveAttribute('data-tauri-drag-region','deep')
  for (const name of ['最大化','还原','最小化','收起到托盘']) {
    await bar.getByRole('button',{name,exact:true}).click()
  }
  expect(await page.evaluate(()=>(window as any).caption)).toEqual(['toggle_maximize','toggle_maximize','minimize','close'])
  expect(await calls(page)).toEqual(['status/'])
})

test('custom options support keyboard, dismissal, focus and theme without native selects',async ({page})=>{
  await page.setViewportSize({width:720,height:620})
  await desktop(page,synced)
  await nav(page,'设置')
  await expect(page.locator('select')).toHaveCount(0)
  const appearance=page.getByRole('combobox',{name:'外观'})
  await appearance.focus()
  await page.keyboard.press('Enter')
  await expect(appearance).toHaveAttribute('aria-expanded','true')
  await expect(page.getByRole('option',{selected:true})).toHaveText('跟随系统')
  await page.keyboard.press('End')
  await expect(page.getByRole('option').last()).toHaveCSS('outline-style','solid')
  await expect(page.getByRole('option',{selected:true})).toHaveText('跟随系统')
  await page.keyboard.press('Escape')
  await expect(appearance).toBeFocused()
  await expect(appearance).toHaveText('跟随系统')
  await page.keyboard.press('Space')
  await page.keyboard.press('End')
  await page.keyboard.press('Enter')
  await expect(appearance).toHaveText('深色')
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
  await appearance.click()
  await expect(page.getByRole('option',{selected:true})).toHaveText('深色')
  await page.locator('h1').click()
  await expect(page.getByRole('listbox')).toHaveCount(0)
  await appearance.click()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('listbox')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/'])
})

test('default landscape window fits the full sidebar and settings without scrolling',async ({page})=>{
  await desktop(page,synced)
  await expect(page.locator('#sidebar .brand')).toHaveText('Suisei')
  const fits = () => page.locator('#content').evaluate(el =>
    el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)
  expect(await fits()).toBe(true)
  await nav(page,'设置')
  expect(await fits()).toBe(true)
  await page.getByRole('combobox',{name:'外观'}).click()
  await expect(page.getByRole('listbox')).toBeVisible()
  await expect(page.getByRole('option')).toHaveCount(3)
})

test('the choice popup stays inside a short window and scrolling dismisses it',async ({page})=>{
  await page.setViewportSize({width:540,height:480})
  await desktop(page,synced)
  await page.locator('#menuToggle').click()
  await nav(page,'设置')
  await page.getByRole('combobox',{name:'界面语言'}).click()
  const popup=page.getByRole('listbox')
  await expect(popup).toBeVisible()
  const bounds=await popup.boundingBox()
  expect(bounds!.y).toBeGreaterThanOrEqual(0)
  expect(bounds!.x).toBeGreaterThanOrEqual(0)
  expect(bounds!.y+bounds!.height).toBeLessThanOrEqual(480)
  expect(bounds!.x+bounds!.width).toBeLessThanOrEqual(540)
  await page.locator('#content').evaluate(el=>el.scrollTop=el.scrollHeight)
  await expect(popup).toHaveCount(0)
})

for (const width of [960, 540]) {
  test('sidebar moves continuously in both directions at ' + width + 'px', async ({page}) => {
    await page.emulateMedia({reducedMotion:'no-preference'})
    await page.setViewportSize({width,height:640})
    await desktop(page,synced)
    for (const opening of [width === 540, width !== 540]) {
      const {start, mid, end, content} = await page.locator('#sidebar').evaluate(async side => {
        const edge = () => side.getBoundingClientRect().right
        const start = edge()
        document.querySelector<HTMLButtonElement>('#menuToggle')!.click()
        await Promise.resolve()
        // Sample the browser's actual transitions without depending on CI frame rates.
        const animations = side.getAnimations()
        for (const a of animations) {
          a.pause()
          a.currentTime = Number(a.effect!.getComputedTiming().endTime) / 2
        }
        const mid = edge()
        const content = document.querySelector('main')!.getBoundingClientRect().left
        for (const a of animations) a.finish()
        return {start, mid, end:edge(), content}
      })
      expect(mid).toBeGreaterThan(Math.min(start, end))
      expect(mid).toBeLessThan(Math.max(start, end))
      expect(end > start).toBe(opening)
      expect(content).toBeCloseTo(width === 540 ? 0 : mid, 0)
    }
    await expect(page.getByRole('navigation')).toHaveCount(width === 540 ? 0 : 1)
    expect(await calls(page)).toEqual(['status/'])
  })
}

test('reduced motion keeps navigation, menus and previews usable without animation', async ({page}) => {
  await page.emulateMedia({reducedMotion:'reduce'})
  await desktop(page,synced)
  const moving = () => page.evaluate(() => document.getAnimations().length)
  await page.locator('#menuToggle').click()
  expect(await page.locator('#sidebar').evaluate(el => el.clientWidth)).toBe(66)
  expect(await moving()).toBe(0)
  await nav(page,'设置')
  const rule = page.getByRole('combobox',{name:'已归档会话'})
  await rule.press('Enter')
  await expect(page.getByRole('listbox')).toBeVisible()
  expect(await moving()).toBe(0)
  await rule.press('End')
  await rule.press('Enter')
  await expect(page.getByRole('dialog')).toBeVisible()
  expect(await moving()).toBe(0)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(rule).toHaveText('固定到主账号')
  expect(await calls(page)).toEqual(['status/','previewRule/follow','cancel/'])
})

test('leaving menus and dialogs relinquish input immediately, even on rapid reopen', async ({page}) => {
  await page.emulateMedia({reducedMotion:'no-preference'})
  await desktop(page,synced)
  await nav(page,'设置')
  const theme = page.getByRole('combobox',{name:'外观'})
  const trusts = page.getByRole('button',{name:/已信任的同步目标/})
  for (const [trigger, role] of [[theme, 'listbox'], [trusts, 'dialog']] as const) {
    for (let i = 0; i < 3; i++) {
      await trigger.press('Enter')
      await expect(page.getByRole(role)).toHaveCount(1)
      await page.keyboard.press('Escape')
      await expect(trigger).toBeFocused()
      expect(await page.getByRole(role).count()).toBe(0)
    }
  }
  await expect(page.locator('dialog, .choice-popup')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/'])
})

test('background updates preserve the status animation until the visible state changes', async ({page}) => {
  await desktop(page,synced)
  const status = page.locator('.status')
  const unchanged = await status.evaluate(async el => {
    const badge = el.querySelector('.art-badge')
    const title = el.querySelector('h1')
    ;(window as any).pushSnapshot({lastSync:'2026-01-02 14:32:20'})
    await Promise.resolve()
    return [badge?.isConnected, title?.isConnected]
  })
  expect(unchanged).toEqual([true,true])
  await page.getByRole('button',{name:'暂停自动同步'}).click()
  await expect(status.getByRole('button',{name:'恢复自动同步'})).toBeVisible()
  expect(await calls(page)).toEqual(['status/','pause/'])
})

test('failed backup inspection is distinct from empty list while unrelated provider errors keep backups visible', async ({page}) => {
  // Obstructed backup storage: must NOT display 0 B / 0 份 / 没有已完成的备份.
  await desktop(page, {
    ...official,
    status: 'error',
    message: 'path_redirected',
    backup: { ...emptySnapshot.backup, bytes: 0, free: 0, completedCount: 0, entries: [], error: 'path_redirected' } as any,
  })
  await nav(page, '备份管理')
  const backupsMain = page.locator('main')
  await expect(backupsMain).not.toContainText('已完成的备份（0 份）')
  await expect(backupsMain).not.toContainText('备份总大小 0 B')
  await expect(backupsMain.getByRole('button', { name: '重试' })).toBeVisible()
  await nav(page, '同步记录')
  await expect(backupsMain).not.toContainText('暂无带备份')
  await expect(backupsMain.getByRole('button', { name: '重试' })).toBeVisible()

  // Unrelated provider error must NOT hide real backups.
  const entry = { id: 'a'.repeat(32), completed: 1767364321000, files: 3, rows: 5, bytes: 4096 }
  await desktop(page, {
    ...official,
    status: 'error',
    provider: '',
    providerName: '',
    message: 'error.routing.takeover',
    backup: { ...emptySnapshot.backup, completedCount: 1, bytes: 4096, free: 10_000_000_000, entries: [entry] },
  })
  await nav(page, '备份管理')
  await expect(page.getByText('已完成的备份（1 份）')).toBeVisible()
  await expect(page.locator('.files li')).toHaveCount(1)
})

test('paused untrusted and revoked relay both show context-sending privacy warning in zh and en, official does not', async ({page}) => {
  for (const [language, expectedContext, expectedApproval] of [
    ['zh', '通过中转站续聊时，Codex 仍可能将已加载的消息发给中转站。', '确认此目标后会恢复自动同步。'],
    ['en', 'When you continue a chat, Codex may still send earlier messages to the relay.', 'Approving this target will resume auto-sync.'],
  ] as const) {
    await desktop(page, { language, provider: 'custom', providerName: 'Acme Relay', trusted: false, status: 'paused', paused: true })
    const status = page.locator('.status')
    await expect(status).toContainText(expectedContext)
    await expect(status).toContainText(expectedApproval)

    // Official paused untrusted must NOT mention relay.
    await desktop(page, { language, provider: 'openai', providerName: 'OpenAI', endpoint: '', trusted: false, status: 'paused', paused: true })
    await expect(status).not.toContainText(expectedContext)
    await expect(status).toContainText(expectedApproval)
  }
})

test('identical relay names have distinguishable accessible menus and revoke dialog reuses provider icon', async ({page}) => {
  const common = { provider: 'custom' as const, providerName: 'Shared Relay', active: lin.id, primary: lin.id, rule: 'fixed' as const, title: 'xyz' }
  await desktop(page, {
    ...official,
    trusts: [
      { ...common, id: 'one', endpoint: 'https://unit.example/a', current: true },
      { ...common, id: 'two', endpoint: 'https://unit.example/b', current: false },
    ],
  })
  await nav(page, '设置')
  await page.getByRole('button', { name: /已信任的同步目标/ }).click()
  const dialog = page.getByRole('dialog')
  const actions = dialog.locator('.trust-row button')
  await expect(actions).toHaveCount(2)
  const labels = await actions.evaluateAll(a => a.map(x => x.getAttribute('aria-label')))
  expect(new Set(labels).size).toBe(2)
  expect(labels[0]).toContain('https://unit.example/a')
  expect(labels[1]).toContain('https://unit.example/b')

  // Opening revoke confirmation reuses the provider gateway icon inside the target card.
  await actions.first().click()
  await page.getByRole('menuitem', { name: '撤销信任' }).click()
  await expect(dialog.locator('.trust-revoke-target svg.provider-icon')).toHaveCount(1)
})

test('rule change to follow explains previous archive may be empty and uses verified trust + prior pause state', async ({page}) => {
  for (const [language, navSettings, field, option, archiveNote, autoButton] of [
    ['zh', '设置', '已归档会话', '跟随未归档会话', '原账号的归档列表可能为空', '信任并应用规则'],
    ['en', 'Settings', 'Archived sessions', 'Follow unarchived sessions', 'previous account’s archive may appear empty', 'Trust and apply rule'],
  ] as const) {
    await desktop(page, { ...official, language, trusted: true, followArchived: false, paused: false })
    await page.evaluate(() => {
      const internals = (window as any).__TAURI_INTERNALS__
      const base = internals.invoke
      internals.invoke = async (cmd: string, args: any) => {
        const state = await base(cmd, args)
        if (args?.action === 'previewRule') return { ...state, status: 'confirm', trusted: false, currentTrust: '' }
        return state
      }
    })
    await nav(page, navSettings)
    await choose(page, field, option)
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText(archiveNote)
    await expect(dialog.getByRole('button', { name: autoButton })).toBeEnabled()
    await page.keyboard.press('Escape')
  }
})

test('rescan failure suppresses duplicate background alert and recovery conflict avoids synonymous heading and first line', async ({page}) => {
  // P3-1: failed rescan shows only the modal alert, NOT the duplicate background .problem banner.
  await desktop(page, { ...official, scanChecked: 4, sessions: repairHits })
  await nav(page, '诊断工具')
  await page.getByRole('button', { name: /会话修复/ }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button', { name: '修复全部（3）' }).click()
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__
    const invoke = api.invoke
    api.invoke = async (cmd: string, args: any) => {
      const result = await invoke(cmd, args)
      if (args?.action === 'sessions') throw 'plan_failed'
      return result
    }
  })
  await dialog.getByRole('button', { name: '修复 3 个会话' }).click()
  await expect(dialog.getByRole('alert')).toContainText('复查失败。请关闭后重新打开「会话修复」复查，无需重复修复。')
  await expect(page.locator('.problem')).toHaveCount(0)

  // P3-2: recovery conflict dialog has distinct reason boundary (not synonymous with title).
  await desktop(page, { ...synced, status: 'recovery', paused: true, files: 2, rows: 3, backup: { ...emptySnapshot.backup, recovery: 'conflict', token: '', bytes: 4096 } })
  await page.getByRole('button', { name: '查看恢复详情' }).click()
  await expect(dialog.locator('h2')).toHaveText('暂时无法安全恢复')
  const firstPara = await dialog.locator('.dialog-body p').first().innerText()
  expect(firstPara).not.toBe('目前无法安全恢复。')
  expect(firstPara).toContain('新消息')
})

test('redacted relay URL displays hidden-segment notice and paused trusted rule change indicates resume', async ({page}) => {
  await desktop(page, {
    ...official,
    provider: 'custom',
    providerName: '',
    endpoint: 'https://relay.example/api/•••/v1',
    trusted: false,
    status: 'waiting',
    paused: false,
  })
  await expect(page.locator('.routes')).toContainText('https://relay.example/api/•••/v1')
  await expect(page.locator('.routes')).toContainText('已隐藏路径中的敏感片段')
  await page.getByRole('button', { name: '查看同步目标' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('已隐藏路径中的敏感片段')
  await page.keyboard.press('Escape')

  // Switching archive rule while paused with a trusted preview indicates resuming auto-sync.
  await desktop(page, { ...official, trusted: true, paused: true, status: 'paused', followArchived: false })
  await nav(page, '设置')
  await choose(page, '已归档会话', '跟随未归档会话')
  await expect(dialog).toContainText('原账号的归档列表可能为空')
  await expect(dialog).not.toContainText('信任并应用规则')
  await expect(dialog.getByRole('button', { name: '应用并恢复自动同步' })).toBeEnabled()
  await page.keyboard.press('Escape')
})

test('540x480 dark mode renders backup read-failed, same-name trusts, and paused untrusted relay without horizontal overflow', async ({page}) => {
  await page.setViewportSize({ width: 540, height: 480 })
  await page.emulateMedia({ colorScheme: 'dark' })
  const common = { provider: 'custom' as const, providerName: 'Shared Relay', active: lin.id, primary: lin.id, rule: 'fixed' as const, title: 'xyz' }
  await desktop(page, {
    ...official,
    provider: 'custom',
    providerName: 'Shared Relay',
    endpoint: 'https://relay.example/api/•••/v1',
    trusted: false,
    paused: true,
    status: 'paused',
    backup: { ...emptySnapshot.backup, error: 'path_redirected' },
    trusts: [
      { ...common, id: 'one', endpoint: 'https://unit.example/a', current: false },
      { ...common, id: 'two', endpoint: 'https://unit.example/b', current: false },
    ],
  })
  await expect(page.locator('.status')).toContainText('通过中转站续聊时，Codex 仍可能将已加载的消息发给中转站。')
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(540)
  await page.locator('#menuToggle').click()
  await nav(page, '备份管理')
  await expect(page.getByRole('button', { name: '重试' })).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(540)
  await page.locator('#menuToggle').click()
  await nav(page, '设置')
  await page.getByRole('button', { name: /已信任的同步目标/ }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('.trust-row')).toHaveCount(2)
  expect(await dialog.locator('.dialog-scroll').evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
})

for (const language of ['zh', 'en'] as const) {
  test('private relay authority stays hidden in all destination views (' + language + ')', async ({page}) => {
    const zh = language === 'zh'
    const hidden = zh ? 'API 地址含敏感信息，已隐藏' : 'API URL hidden because it contains sensitive information'
    const item = {
      id:'relay', title:'', provider:'custom' as const, providerName:'QA Relay', endpoint:'•••',
      primary:lin.id, active:lin.id, rule:'fixed' as const, current:true,
    }
    await desktop(page, {
      ...official, language, provider:'custom', providerName:item.providerName, endpoint:item.endpoint,
      status:'paused', paused:true, trusted:false, trusts:[{...item,current:false}], currentTrust:'',
    })
    await expect(page.locator('.routes')).toContainText(hidden)
    await page.locator('.actions button.primary').first().click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText(hidden)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await nav(page, zh ? '诊断工具' : 'Diagnostics')
    await page.getByRole('button',{name: zh ? /CC Switch 配置/ : /CC Switch settings/}).click()
    await expect(dialog).toContainText(hidden)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await nav(page, zh ? '设置' : 'Settings')
    await page.getByRole('button',{name: zh ? /已信任的同步目标/ : /Trusted sync targets/}).click()
    await expect(dialog.locator('.trust-row')).toContainText(hidden)
    await expect(dialog).not.toContainText('•••')
  })
}

test('a relay never inherits the primary label or missing-account placeholder', async ({page}) => {
  const relay = { ...officialTrust, title:'', id:'relay', provider:'custom' as const,
    providerName:'Test Gateway', endpoint:'https://relay.example/v1' }
  await desktop(page, {...official, active:mei.id, login:mei.id, profiles:[mei],
    trusts:[officialTrust,relay]})
  await nav(page,'设置')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  const dialog = page.getByRole('dialog')
  const rows = dialog.locator('.trust-row')
  await expect(rows.first()).toContainText('主账号')
  await expect(rows.first()).toContainText('姓名和邮箱暂不可用')
  await expect(dialog.getByText(/请在 CC Switch 核对对应的 OpenAI 账号和工作区/)).toHaveCount(1)
  await expect(rows.last()).toContainText('Test Gateway')
  await expect(rows.last()).toContainText('https://relay.example/v1')
  await expect(rows.last().locator('.trust-account,.primary-tag,.trust-archive')).toHaveCount(0)
  await rows.last().getByRole('button').click()
  await page.getByRole('menuitem').click()
  await expect(dialog.locator('.trust-account')).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(rows).toHaveCount(2)
  expect(await calls(page)).toEqual(['status/'])
})

test('same URL distinguishes archive rules without revealing legacy owners, and OpenAI shows workspaces', async ({page}) => {
  const second = {...lin,id:'user-M7xA4s · ws-6uJ3Gh'}
  const relay = {...officialTrust, title:'', provider:'custom' as const,
    providerName:'Test Gateway', endpoint:'https://relay.example/v1'}
  await desktop(page,{...official,active:second.id,login:second.id,profiles:[lin,second],
    trusts:[relay,{...relay,id:'second',active:second.id,rule:'follow'}]})
  const routes = page.locator('.routes .row')
  await expect(routes.first()).toContainText('6uJ3Gh')
  await expect(routes.last()).toContainText('3vB_9X')
  await nav(page,'设置')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  const rows = page.getByRole('dialog').locator('.trust-row')
  await expect(rows.first()).toContainText('固定到 OpenAI')
  await expect(rows.last()).toContainText('归档跟随未归档会话')
  await expect(page.getByRole('dialog')).not.toContainText(/3vB_9X|6uJ3Gh|user-|ws-/)
  await expect(rows.first().getByRole('button')).toHaveAccessibleName(/固定到 OpenAI/)
})

test('sign-in without a username falls back to the mailbox only at display time', async ({page}) => {
  await desktop(page,{...official,profiles:[{...lin,name:''}]})
  await expect(page.locator('.account-name').first()).toHaveText(lin.email)
  await expect(page.locator('.account-email')).toHaveCount(0)
  await nav(page,'设置')
  await page.getByRole('button',{name:/主账号/}).click()
  const dialog=page.getByRole('dialog')
  await expect(dialog.locator('.fact')).toHaveCount(1)
  await expect(dialog).toContainText('工作区代号 3vB_9X')
  await expect(dialog).toContainText('姓名和邮箱从 CC Switch 自动补全')
  await expect(dialog).toContainText('只保存在本机')
})

test('all sessions busy stays distinct from a completed sync and never asks for an empty write', async ({page}) => {
  await desktop(page, {...official, status:'waiting', threads:3, busy:3})
  await page.getByRole('button',{name:'检查变更'}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('h2')).toHaveText('3 个会话等待同步')
  await expect(dialog).toContainText('空闲后会自动重试')
  await expect(dialog).not.toContainText(/无需同步|会话文件 0|索引记录 0|未更新时/)
  await expect(dialog.getByRole('button')).toHaveCount(1)
  await page.keyboard.press('Escape')
  expect(await calls(page)).toEqual(['status/', 'preview/', 'cancel/'])
})

test('no primary account is not an account source, and readonly controls explain local restrictions', async ({page}) => {
  await desktop(page, {status:'setup', provider:'openai', providerName:'OpenAI', source:'', primary:'', active:'', login:''})
  await nav(page,'诊断工具')
  await expect(page.locator('#content')).toContainText('尚未绑定主账号')
  await expect(page.locator('#content')).not.toContainText('使用主账号')
  await desktop(page, {...official, writable:false, mac:true, status:'readonly'})
  await nav(page,'备份管理')
  await expect(page.locator('#content')).toContainText('不能更改保留规则或删除备份')
  await expect(page.locator('#content')).toContainText('可在「同步概览」允许修改')
  await expect(page.locator('#content')).not.toContainText('没有已完成的备份')
  await nav(page,'诊断工具')
  await expect(page.locator('#content')).toContainText('不能修复会话')
  await nav(page,'设置')
  await expect(page.locator('#content')).toContainText('不能更改归档规则')
})

test('future deletion criteria stay visible when there is nothing to delete now', async ({page}) => {
  await desktop(page, {...official, retention:30})
  await nav(page,'备份管理')
  await choose(page,'保留数量','5 份')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('本次不删除备份')
  await expect(dialog).toContainText('超过 30 天或排在最近 5 份之外')
  await expect(dialog).toContainText('保留最近一份可用备份和恢复所需的备份')
  await expect(dialog).not.toContainText('无法撤销')
  await page.keyboard.press('Escape')
  await choose(page,'保留期限','不限天数')
  await expect(dialog).toContainText('以后不会自动删除备份')
  await expect(dialog).not.toContainText('超过 30 天')
})

test('working state keeps account identity accurate and blocks only changes requiring the worker', async ({page}) => {
  await desktop(page,{...official,login:mei.id,active:mei.id,profiles:[lin,mei],trusts:[officialTrust]})
  const push = (status:string) => page.evaluate(status => (window as any).pushSnapshot({status}), status)
  await nav(page,'设置')
  const modal = page.getByRole('dialog')
  await page.locator('.settings .row').first().click()
  const rebind = modal.getByRole('button',{name:'预览主账号变更'})
  await expect(rebind).toBeEnabled()
  await push('working')
  await expect(rebind).toBeDisabled()
  await expect(modal).toContainText('同步完成后可更换主账号')
  await expect(modal).not.toContainText('当前账号就是主账号')
  await expect(modal).toContainText(lin.email)
  await expect(modal).toContainText(mei.email)
  await push('synced')
  await expect(rebind).toBeEnabled()
  await page.keyboard.press('Escape')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  await modal.locator('.row-menu-trigger').click()
  await page.getByRole('menuitem').click()
  await push('working')
  await expect(modal.getByRole('button',{name:'撤销信任'})).toBeDisabled()
  await expect(modal.getByRole('status')).toContainText('正在同步')
  await modal.getByRole('button',{name:'取消'}).click()
  await expect(modal.locator('.row-menu-trigger')).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('combobox',{name:'界面语言'})).toBeDisabled()
  await expect(page.getByRole('switch')).toBeDisabled()
  await expect(page.getByRole('combobox',{name:'外观'})).toBeEnabled()
  await page.getByRole('button',{name:'本地数据位置'}).click()
  await expect(modal.getByRole('button',{name:'两项均恢复默认'})).toBeDisabled()
  await expect(modal.getByRole('button',{name:/更改目录/}).first()).toBeDisabled()
  await page.keyboard.press('Escape')
  expect(await calls(page)).toEqual(['status/'])
  await push('synced')
  await page.getByRole('switch').click()
  await expect(page.getByRole('switch')).toHaveAttribute('aria-checked','true')
  expect(await calls(page)).toEqual(['status/','autostart/true'])
})

test('same account and signed-out hints remain truthful when auto-sync starts', async ({page}) => {
  await desktop(page,official)
  await nav(page,'设置')
  await page.locator('.settings .row').first().click()
  const dialog=page.getByRole('dialog')
  await page.evaluate(()=>(window as any).pushSnapshot({status:'working'}))
  await expect(dialog).toContainText('当前账号就是主账号')
  await page.evaluate(()=>(window as any).pushSnapshot({status:'working',login:''}))
  await expect(dialog).toContainText('请在 CC Switch 选择 OpenAI 直连')
  await expect(dialog).not.toContainText('当前账号就是主账号')
})

test('relay consent and expired preview reason stay beside the action in compact windows', async ({page}) => {
  await page.emulateMedia({colorScheme:'dark'})
  for (const language of ['zh','en'] as const) {
    const zh = language === 'zh'
    await desktop(page,{language,primary:lin.id,active:mei.id,profiles:[lin,mei],source:'',
      providerName:'Northstar',threads:42,archives:9,busy:3,busyTitles:['网络拥塞控制实验','整理项目说明与发布记录']})
    await expect(page.locator('.provider .led')).toHaveCount(0)
    const opener=page.locator('main .actions .primary')
    await opener.press('Enter')
    const modal=page.getByRole('dialog')
    for(const [width,height] of [[540,480],[920,561],[960,640],[540,480]]) {
      await page.setViewportSize({width,height})
      await expect(modal.locator('.relay-warning')).toBeInViewport({ratio:1})
      await expect(modal.locator('.relay-warning')).toContainText(zh?'API Key':'API key')
      await expect(modal.locator('.primary')).toBeInViewport({ratio:1})
      await expect(modal.locator('.primary')).toBeEnabled()
    }
    await modal.locator('.dialog-scroll').evaluate(el=>el.scrollTop=el.scrollHeight)
    await page.evaluate(()=>(window as any).pushSnapshot({token:'',status:'waiting',message:'preview_expired'}))
    await expect(modal.getByRole('alert')).toBeInViewport({ratio:1})
    await expect(modal.getByRole('alert')).toContainText(zh?'预览已失效':'out of date')
    await expect(modal.locator('.primary')).toBeDisabled()
    await page.keyboard.press('Escape')
    await expect(opener).toBeFocused()
    expect(await calls(page)).toEqual(['status/','preview/','cancel/'])
    await desktop(page,{...official,language,primary:'',trusted:false,status:'setup',paused:true,threads:24,files:18,rows:24})
    await page.locator('.actions .primary').click()
    await expect(modal.getByText(zh?/本机其他账号/:/Other accounts on this device/)).toBeInViewport({ratio:1})
    await expect(modal.locator('.primary')).toBeInViewport({ratio:1})
  }
})

test('short quantity menu never covers its opener or caption and scrolls to keyboard choices', async ({page}) => {
  await page.setViewportSize({width:540,height:480})
  await desktop(page,{...official,retentionCount:3})
  await page.locator('#menuToggle').click()
  await nav(page,'备份管理')
  const field=page.getByRole('combobox',{name:'保留数量'})
  const popup=page.getByRole('listbox')
  await field.click()
  await expect(popup).toBeVisible()
  const menu=await popup.boundingBox(), trigger=await field.boundingBox(), bar=await page.locator('.titlebar').boundingBox()
  expect(menu!.y).toBeGreaterThanOrEqual(bar!.y+bar!.height)
  expect(menu!.y+menu!.height<=trigger!.y || menu!.y>=trigger!.y+trigger!.height).toBe(true)
  await page.mouse.click(trigger!.x+trigger!.width/2,trigger!.y+trigger!.height/2)
  await expect(popup).toHaveCount(0)
  await expect(field).toBeFocused()
  await field.press('End')
  await expect(page.getByRole('option').last()).toBeInViewport({ratio:1})
  await field.press('Home')
  await expect(page.getByRole('option').first()).toBeInViewport({ratio:1})
  await field.press('ArrowUp')
  await expect(page.getByRole('option').last()).toBeInViewport({ratio:1})
  await field.press('Escape')
  expect(await calls(page)).toEqual(['status/'])
})

test('identical relay rows share visible disambiguators with confirmation and preserve the list position', async ({page}) => {
  const trusts=Array.from({length:10},(_,i)=>({...officialTrust,id:String(i).repeat(64),title:'',active:mei.id,
    provider:'custom' as const,providerName:'Studio Gateway',endpoint:'https://gateway.example.org/v1'}))
  await desktop(page,{...official,trusts,profiles:[lin,mei]})
  await nav(page,'设置')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  const modal=page.getByRole('dialog')
  const scroll=modal.locator('.dialog-scroll')
  const row=modal.locator('.trust-row').last()
  const trigger=row.locator('.row-menu-trigger')
  await expect(row).toContainText('第 10 项')
  await expect(modal.locator('.trust-row').first()).toContainText('第 1 项')
  await modal.locator('.row-menu-trigger').first().press('Enter')
  await expect(page.getByRole('menuitem')).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(modal.locator('.row-menu-trigger').nth(1)).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('menuitem')).toBeFocused()
  await page.keyboard.press('Shift+Tab')
  await expect(modal.locator('.row-menu-trigger').first()).toBeFocused()
  await scroll.evaluate(el=>el.scrollTop=el.scrollHeight)
  await expect(trigger).toBeInViewport()
  const at=await scroll.evaluate(el=>el.scrollTop)
  expect(at).toBeGreaterThan(0)
  await trigger.click()
  await page.getByRole('menuitem').click()
  await expect(modal.locator('.trust-revoke-target')).toContainText('第 10 项')
  await page.keyboard.press('Escape')
  await expect(trigger).toBeFocused()
  expect(await scroll.evaluate(el=>el.scrollTop)).toBe(at)
  // A scroll queued before opening can arrive after the menu takes focus.
  await scroll.evaluate(async el=>{
    const scrolled=new Promise<void>(resolve=>el.addEventListener('scroll',()=>resolve(),{once:true}))
    el.scrollTop-=20
    el.querySelector<HTMLButtonElement>('.trust-row:last-child .row-menu-trigger')!.click()
    await scrolled
  })
  await expect(page.getByRole('menuitem')).toBeFocused()
  await scroll.evaluate(el=>el.scrollTop=0)
  await expect(page.getByRole('menu')).toHaveCount(0)
  expect(await calls(page)).toEqual(['status/'])
})

test('folder reset and both pickers require a review before changing settings', async ({page}) => {
  await desktop(page,{...official,home:'/old/codex',cc:'/old/cc',trusts:[officialTrust]})
  await nav(page,'设置')
  const modal=page.getByRole('dialog')
  const open=page.getByRole('button',{name:'本地数据位置'})
  for(const index of [0,1,2]) {
    await open.click()
    if (index === 2) await modal.getByRole('button',{name:'两项均恢复默认'}).click()
    else await modal.getByRole('button',{name:/更改目录/}).nth(index).click()
    const name=index===1?'cc':'codex'
    await expect(modal).toContainText('/old/'+name)
    await expect(modal).toContainText('/new/'+name)
    await expect(modal).toContainText('会话留在原目录，备份保存在 Suisei 中')
    await expect(modal.locator('.primary')).toHaveText('切换目录并重置设置')
    expect(await calls(page)).not.toContain('confirmPaths/folders')
    if(index < 2) {
      await modal.getByRole('button',{name:'取消'}).click()
      await expect(open).toBeEnabled()
      await expect(page.locator('.settings')).toContainText(lin.email)
    }
  }
  await modal.locator('.primary').click()
  await expect(modal).toHaveCount(0)
  await expect(page.locator('#toast')).toContainText('请重新确认同步目标')
  expect(await calls(page)).toEqual(['status/','pickHome/','cancel/','pickCc/','cancel/','resetPaths/','confirmPaths/folders'])
})

test('return from repair rechecks selected items, preserves scroll and drops changed matches', async ({page})=>{
  const sessions=Array.from({length:18},(_,i)=>({id:'session-'+i,title:'待修复会话 '+i,hits:i+1}))
  await desktop(page,{...official,scanChecked:36,sessions})
  await nav(page,'诊断工具')
  await page.getByRole('button',{name:/会话修复/}).click()
  const dialog=page.getByRole('dialog')
  const items=dialog.getByRole('checkbox')
  await items.nth(2).check()
  await items.last().check()
  const body=dialog.locator('.dialog-scroll')
  const top=await body.evaluate(el=>el.scrollTop)
  expect(top).toBeGreaterThan(0)
  const select=dialog.getByRole('button',{name:'修复所选（2）'})
  await select.click()
  await dialog.getByRole('button',{name:'返回修改'}).click()
  await expect(items.nth(2)).toBeChecked()
  await expect(items.last()).toBeChecked()
  expect(await body.evaluate(el=>el.scrollTop)).toBe(top)
  await select.click()
  await page.evaluate(()=>{
    const api=(window as any).__TAURI_INTERNALS__, invoke=api.invoke
    api.invoke=async(cmd:string,args:any)=>{
      const state=await invoke(cmd,args)
      if(args?.action==='sessions') state.sessions[2].hits++
      return state
    }
  })
  await page.keyboard.press('Escape')
  await expect(items.nth(2)).not.toBeChecked()
  await expect(items.last()).toBeChecked()
  await expect(dialog).toContainText('扫描结果或同步目标已变化')
  await dialog.getByRole('button',{name:'修复所选（1）'}).click()
  await page.evaluate(()=>{
    const api=(window as any).__TAURI_INTERNALS__, invoke=api.invoke
    api.invoke=async(cmd:string,args:any)=>{
      const state=await invoke(cmd,args)
      if(args?.action==='sessions') state.currentTrust='other'
      return state
    }
  })
  await page.keyboard.press('Escape')
  await expect(items.last()).not.toBeChecked()
  expect((await calls(page)).filter(v=>v==='sessions/')).toHaveLength(4)
  expect(await calls(page)).not.toContain('repair/once')
})

test('history disambiguates close timestamps and cancel restores focus to the backup row',async ({page})=>{
  const entries=Array.from({length:12},(_,i)=>({
    id:i.toString(16).repeat(32),completed:1767364355000-i*10000,files:i+5,rows:7,bytes:1024,
  }))
  await desktop(page,{...official,backup:{...emptySnapshot.backup,completedCount:entries.length,entries}})
  await nav(page,'同步记录')
  const rows=page.locator('.history .row')
  await expect(rows.first().locator('time')).toHaveText(/\d\d:\d\d:35/)
  await expect(rows.nth(1).locator('time')).toHaveText(/\d\d:\d\d:25/)
  await expect(rows.first()).toContainText('会话文件 5')
  await expect(rows.nth(1)).toContainText('会话文件 6')
  await nav(page,'备份管理')
  const button=page.locator('.backup-actions .backup-action:last-child').last()
  const content=page.locator('#content')
  await button.focus()
  // WebKit can dispatch focus before scrolling the keyboard target into view.
  await expect(button).toBeInViewport({ratio:1})
  const at=await content.evaluate(el=>el.scrollTop)
  expect(at).toBeGreaterThan(0)
  await button.press('Enter')
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(button).toBeFocused()
  await expect(button).toBeInViewport({ratio:1})
  expect(await content.evaluate(el=>el.scrollTop)).toBe(at)
  await nav(page,'设置')
  await page.locator('.titlebar .icon').nth(1).click()
  await expect(button).toBeInViewport()
  expect(await content.evaluate(el=>el.scrollTop)).toBe(at)
  expect(await calls(page)).toEqual(['status/','previewDeleteBackup/'+entries.at(-1)!.id,'cancel/'])
})

test('default binding and relay previews fit the privacy and impact text above the actions', async ({page}) => {
  for (const binding of [true,false]) {
    await desktop(page, binding
      ? {...official,primary:'',trusted:false,status:'setup',paused:true,threads:24,files:18,rows:24}
      : {primary:lin.id,active:mei.id,profiles:[lin,mei],source:'',status:'confirm'})
    await page.getByRole('button',{name:binding ? /预览同步设置/ : /查看同步目标/}).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.locator('details,summary')).toHaveCount(0)
    await expect(dialog.locator('.sync-notes')).toBeInViewport({ratio:1})
    await expect(dialog.locator('.impact')).toContainText('本机备份')
    if (!binding) {
      await expect(dialog.locator('.relay-warning')).toBeInViewport({ratio:1})
      await page.setViewportSize({width:540,height:480})
      await expect(dialog.locator('.relay-warning')).toBeInViewport({ratio:1})
      await expect(dialog.locator('.dialog-foot .primary')).toBeInViewport({ratio:1})
    }
    expect(await dialog.locator('.dialog-scroll').evaluate(el=>el.scrollHeight<=el.clientHeight+1)).toBe(true)
    await page.keyboard.press('Escape')
  }
})
