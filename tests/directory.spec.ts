import {expect, test, type Page} from '@playwright/test'
import {emptySnapshot, isSnapshot, type Catalog, type TrustEntry, type WireSnapshot} from '../src/contract'
import {desktop} from './fixtures/desktop'

test.use({reducedMotion:'reduce'})

const personal = 'user-A11ce0 · ws-Sn0w01'
const team = 'user-A11ce0 · ws-F0re57'
const account = {name:'Lin',email:'lin@example.invalid',current:false,primary:false,trusted:false,selectable:true}
const catalog: Catalog = {
  incomplete:false,
  accounts:[
    {...account,label:personal,key:'a'.repeat(43),current:true},
    {...account,label:team,key:'b'.repeat(43)},
    {...account,label:'',key:'c'.repeat(43),name:'',email:'pending@example.invalid',selectable:false},
  ],
  providers:[
    {key:'d'.repeat(43),name:'Tide API',endpoint:'https://tide.example/v1',available:true,trusted:false,current:false},
    {key:'e'.repeat(43),name:'Orbit API',endpoint:'https://orbit.example/v1',available:true,trusted:false,current:false},
    {key:'f'.repeat(43),name:'Lab API',endpoint:'',available:false,trusted:false,current:false},
  ],
}
const setup: Partial<WireSnapshot> = {
  status:'setup',primary:'',login:personal,active:personal,provider:'openai',providerName:'',endpoint:'',
  message:'primary_required',trusted:false,paused:true,trusts:[],catalog,
}
const trusts: TrustEntry[] = [
  {id:'one',title:'',provider:'openai',primary:team,active:personal,current:true,rule:'fixed'},
  {id:'two',title:'',provider:'openai',primary:team,active:team,rule:'fixed'},
  {id:'three',title:'',provider:'custom',providerName:'Tide API',endpoint:'https://tide.example/v1',primary:team,active:team,rule:'fixed'},
  {id:'four',title:'',provider:'custom',providerName:'Orbit API',endpoint:'https://orbit.example/v1',primary:team,active:personal,rule:'follow'},
]
const bound: Partial<WireSnapshot> = {
  ...setup,status:'synced',message:'',paused:false,primary:team,trusts,currentTrust:'one',trusted:true,
  profiles:[personal,team].map(id => ({id,name:account.name,email:account.email})),
  catalog:{...catalog,accounts:catalog.accounts.map(a => ({...a,primary:a.label === team,trusted:a.selectable})),
    providers:catalog.providers.map(p => ({...p,trusted:p === catalog.providers[0]}))},
}
const commands = (page:Page) => page.evaluate(() => (window as any).calls.filter((s:string) => !s.startsWith('status/')))
async function settings(page: Page, title: string, language='zh') {
  const nav = page.getByRole('navigation').getByRole('button',{name:language==='en'?'Settings':'设置',exact:true})
  await expect(page.locator('#menuToggle').or(nav).first()).toBeAttached()
  if (!await nav.isVisible()) await page.locator('#menuToggle').click()
  await nav.click()
  await page.getByRole('button',{name:new RegExp(title)}).first().click()
  await expect(page.getByRole('dialog')).toBeVisible()
}
async function fits(page: Page) {
  const overflow = await page.getByRole('dialog').evaluate(d => {
    const bounds = d.getBoundingClientRect()
    return bounds.top < -1 || bounds.bottom > innerHeight+1 ||
      [d,...d.querySelectorAll('.dialog-scroll,.row,.dialog-foot')].some(e => e.scrollWidth > e.clientWidth+1)
  })
  expect(overflow).toBe(false)
}

test('catalog wire values reject duplicate keys, ambiguous roles and empty selectable identities', () => {
  const wire = {...emptySnapshot,catalog}
  expect(isSnapshot(wire)).toBe(true)
  for (const change of [{key:catalog.accounts[0].key},{current:true},{label:''},{key:'short'}]) {
    const invalid = structuredClone(wire)
    Object.assign(invalid.catalog.accounts[1],change)
    expect(isSnapshot(invalid)).toBe(false)
  }
})

test('unbound discovery, primary choice and a separate cancellable first sync', async ({page}) => {
  await desktop(page,setup)
  await page.getByRole('button',{name:'选择主账号'}).click()
  const rows = page.locator('.account-row')
  await expect(rows).toHaveCount(3)
  await expect(page.locator('.api-row')).toHaveCount(3)
  await expect(rows.nth(0)).toContainText('当前')
  await expect(rows.nth(0)).toContainText('未信任')
  await expect(rows.nth(1)).toContainText('F0re57')
  await expect(rows.nth(2)).toBeDisabled()
  await expect(rows.nth(2)).toContainText('无法核对身份')
  await expect(rows.nth(2)).toContainText('pending@example.invalid')
  await expect(page.locator('.api-row').last()).toContainText('无法核对')
  const choose = page.getByRole('button',{name:'设为主账号'})
  await expect(choose).toBeDisabled()
  await rows.nth(1).click()
  await expect(rows.nth(1)).toHaveAttribute('aria-pressed','true')
  expect(await commands(page)).toEqual([])
  await choose.click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  const set = 'selectPrimary/'+catalog.accounts[1].key
  expect(await commands(page)).toEqual([set])
  await page.getByRole('button',{name:/查看同步目标/}).click()
  await page.getByRole('radio',{name:'跟随未归档会话'}).check()
  await expect(page.getByRole('button',{name:'信任并同步'})).toBeEnabled()
  await page.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).first().click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect(await commands(page)).toEqual([set,'preview/','previewRule/follow','cancel/'])
  await settings(page,'账号与 API 服务商')
  await expect(rows.nth(1)).toContainText('主账号')
  await expect(rows.nth(1)).toContainText('未信任')
  await expect(rows.first()).toContainText('当前')
})

test('English compact account picker shows the active API without granting or switching it', async ({page}) => {
  await page.setViewportSize({width:540,height:480})
  await page.emulateMedia({colorScheme:'dark'})
  const api = structuredClone(catalog)
  api.accounts[0].current = false
  api.providers[0].current = true
  await desktop(page,{...setup,language:'en',login:'',active:'',provider:'custom',providerName:'Tide API',
    endpoint:api.providers[0].endpoint,catalog:api})
  await settings(page,'Accounts and API providers','en')
  await expect(page.locator('.api-row').first()).toContainText('Current')
  await expect(page.locator('.api-row').first()).toContainText('Not trusted')
  await expect(page.locator('.api-row button')).toHaveCount(0)
  await page.locator('.account-row').first().click()
  await fits(page)
  await page.getByRole('button',{name:'Set as primary'}).click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect(await commands(page)).toEqual(['selectPrimary/'+api.accounts[0].key])
})

test('catalog stays visible in read-only mode and when no route can be verified', async ({page}) => {
  const data = structuredClone(catalog)
  data.incomplete = true
  data.accounts[0].current = false
  await desktop(page,{...setup,status:'readonly',mac:true,writable:false,provider:'',login:'',active:'',catalog:data})
  await settings(page,'账号与 API 服务商')
  await expect(page.locator('.account-row:enabled')).toHaveCount(0)
  await expect(page.locator('.api-row')).toHaveCount(3)
  await expect(page.getByRole('button',{name:'设为主账号'})).toBeDisabled()
  await page.evaluate(() => (window as any).pushSnapshot({status:'error',writable:true}))
  await page.locator('.account-row').first().click()
  data.accounts.shift()
  await page.evaluate(catalog => (window as any).pushSnapshot({status:'error',writable:true,catalog}),data)
  await expect(page.getByRole('button',{name:'设为主账号'})).toBeDisabled()
  await expect(page.getByText(/账号资料有变/)).toBeVisible()
  expect(await commands(page)).toEqual([])
})

test('current login, saved primary and trust are distinct in the same list', async ({page}) => {
  await desktop(page,bound)
  await settings(page,'账号与 API 服务商')
  const rows = page.locator('.account-row')
  await expect(rows.first()).toContainText('当前')
  await expect(rows.first()).not.toContainText('主账号')
  await expect(rows.nth(1)).toContainText('主账号')
  await expect(rows.nth(1)).toBeDisabled()
  await expect(rows.nth(1)).toContainText('已信任')
  await expect(page.locator('.api-row').first()).toContainText('已信任')
  await expect(page.locator('.api-row').nth(1)).toContainText('未信任')
  await fits(page)
  expect(await commands(page)).toEqual([])
})

test('drag a target using its handle, save only the permutation, and reopen with the same roles', async ({page}) => {
  await desktop(page,bound)
  await settings(page,'已信任的同步目标')
  const rows = page.locator('.trust-row')
  const text = rows.first().locator('.trust-account')
  await expect(text).toContainText('工作区代号')
  await expect(text.locator('.account-workspace')).toHaveText('Sn0w01')
  expect(await text.evaluate(e => getComputedStyle(e).fontFamily === getComputedStyle(document.body).fontFamily)).toBe(true)
  await page.getByRole('button',{name:'排序',exact:true}).click()
  const done = page.getByRole('button',{name:'完成',exact:true})
  await expect(done).toBeDisabled()
  const grip = page.locator('.grip')
  await expect(grip).toHaveCount(4)
  const start = (await grip.nth(2).boundingBox())!
  const end = (await grip.first().boundingBox())!
  const x = start.x + start.width/2
  await page.mouse.move(x,start.y+start.height/2)
  await page.mouse.down()
  await page.mouse.move(x,end.y+4,{steps:16})
  await expect(page.locator('.moving')).toHaveCount(1)
  await page.mouse.up()
  await expect(rows.first()).toContainText('Tide API')
  expect(await commands(page)).toEqual([])
  await done.click()
  await expect(grip).toHaveCount(0)
  expect(await commands(page)).toEqual(['orderTrusts/'+JSON.stringify({
    before:['one','two','three','four'],after:['three','one','two','four'],
  })])
  await page.keyboard.press('Escape')
  await page.getByRole('button',{name:/已信任的同步目标/}).click()
  await expect(rows.first()).toContainText('Tide API')
  await expect(rows.nth(1)).toContainText('当前')
  await expect(rows.nth(2)).toContainText('主账号')
  await fits(page)
})

test('keyboard ordering cancels with Escape and rejects a stale order in a narrow dark window', async ({page}) => {
  await page.setViewportSize({width:540,height:480})
  await page.emulateMedia({colorScheme:'dark'})
  await desktop(page,{...bound,language:'en'})
  await settings(page,'Trusted sync targets','en')
  const reorder = page.getByRole('button',{name:'Reorder',exact:true})
  const rows = page.locator('.trust-row')
  await reorder.click()
  const grip = page.locator('.grip')
  await grip.last().press('Home')
  await expect(rows.first()).toContainText('Orbit API')
  await expect(grip.first()).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(rows.nth(1)).toContainText('Orbit API')
  await fits(page)
  await page.keyboard.press('Escape')
  await expect(reorder).toBeFocused()
  await expect(rows.last()).toContainText('Orbit API')
  await reorder.click()
  await grip.first().press('End')
  await expect(page.getByRole('button',{name:'Done',exact:true})).toBeEnabled()
  await page.evaluate(trusts => (window as any).pushSnapshot({trusts}),trusts.slice(0,-1))
  await expect(page.getByText(/The list changed/)).toBeVisible()
  await expect(page.getByRole('button',{name:'Done',exact:true})).toBeDisabled()
  await page.getByRole('button',{name:'Cancel',exact:true}).click()
  await expect(rows).toHaveCount(3)
  expect(await commands(page)).toEqual([])
})

test('keyboard drag alternative keeps focus and cannot revoke a target during reorder', async ({page}) => {
  await desktop(page,bound)
  await settings(page,'已信任的同步目标')
  await page.getByRole('button',{name:'排序',exact:true}).click()
  const grip = page.locator('.grip')
  await grip.nth(1).press('ArrowUp')
  await expect(grip.first()).toBeFocused()
  await expect(page.locator('.trust-row').first()).toContainText('主账号')
  await expect(page.locator('.trust-row button:not(.grip)')).toHaveCount(0)
  await expect(page.getByRole('button',{name:'完成',exact:true})).toBeEnabled()
  await fits(page)
})

test('first API approval keeps the privacy warning and controls visible at 540 × 480', async ({page}) => {
  await page.setViewportSize({width:540,height:480})
  const api = structuredClone(catalog)
  api.accounts[0].current = false
  api.accounts[1].primary = true
  api.providers[0].current = true
  await desktop(page,{...setup,status:'paused',message:'primary_selected',login:'',active:team,primary:team,
    provider:'custom',providerName:'Tide API',endpoint:api.providers[0].endpoint,source:'primary',catalog:api})
  await page.getByRole('button',{name:/查看同步目标/}).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('.relay-warning')).toBeInViewport({ratio:1})
  await expect(dialog.locator('.dialog-foot .primary')).toBeInViewport({ratio:1})
  await expect(dialog.locator('details,summary')).toHaveCount(0)
  await expect(dialog.locator('.dialog-scroll .impact')).toContainText('本机备份')
  await expect(dialog.getByRole('radio',{name:'固定到主账号'})).toBeChecked()
  expect(await commands(page)).toEqual(['preview/'])
  await fits(page)
})

test('a single trust has no reorder entry and the empty list remains accessible', async ({page}) => {
  await desktop(page,{...bound,trusts:trusts.slice(0,1)})
  await settings(page,'已信任的同步目标')
  await expect(page.locator('.trust-row')).toHaveCount(1)
  await expect(page.locator('.order-tool')).toHaveCount(0)
  await page.evaluate(() => (window as any).pushSnapshot({trusts:[],trusted:false,paused:true,currentTrust:''}))
  await expect(page.locator('.trust-row')).toHaveCount(0)
  await expect(page.locator('.order-tool')).toHaveCount(0)
  await expect(page.getByRole('dialog')).toBeVisible()
  expect(await commands(page)).toEqual([])
})

test('dragging near the edge scrolls a long list and cancelling leaves the saved order intact', async ({page}) => {
  await page.setViewportSize({width:540,height:480})
  await page.emulateMedia({colorScheme:'dark'})
  const many = Array.from({length:16}, (_,i): TrustEntry => ({
    ...trusts[2],id:'row-'+i,providerName:'Service '+(i+1),endpoint:'https://provider'+i+'.example/v1',
  }))
  await desktop(page,{...bound,language:'en',trusts:many,currentTrust:'',trusted:false})
  await settings(page,'Trusted sync targets','en')
  await page.getByRole('button',{name:'Reorder',exact:true}).click()
  const scroll = page.locator('.dialog-scroll')
  const box = (await scroll.boundingBox())!
  const grip = (await page.locator('.grip').first().boundingBox())!
  const x = grip.x + grip.width/2
  await page.mouse.move(x,grip.y+grip.height/2)
  await page.mouse.down()
  await page.mouse.move(x,box.y+box.height-4,{steps:8})
  await expect.poll(() => scroll.evaluate(e => e.scrollTop)).toBeGreaterThan(100)
  await page.mouse.up()
  await expect(page.locator('.trust-row').first().locator('b')).toHaveText('Service 2')
  await page.getByRole('button',{name:'Cancel',exact:true}).click()
  await expect(page.locator('.trust-row').first().locator('b')).toHaveText('Service 1')
  await page.getByRole('button',{name:'Reorder',exact:true}).click()
  await page.locator('.grip').first().press('ArrowDown')
  await expect(page.getByRole('button',{name:'Done',exact:true})).toBeEnabled()
  await fits(page)
  expect(await commands(page)).toEqual([])
})
