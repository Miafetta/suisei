import {expect, test, type Page} from '@playwright/test'
import {emptySnapshot, isSnapshot, type WireSnapshot} from '../src/contract'
import {desktop} from './fixtures/desktop'

test.use({reducedMotion:'reduce', viewport:{width:540,height:480}})

const primary = 'user-First1 · ws-Archi1'
const active = 'user-Second · ws-Studi2'
const provider = {key:'P'.repeat(43),name:'Tide API',endpoint:'https://tide.example/v1',
  available:true,current:true,trusted:false,authorized:false}
const pair = {from:primary,to:active,count:14,reusable:true}
const apiState:WireSnapshot = {
  ...emptySnapshot, primary, active, login:'', provider:'custom', providerName:provider.name,
  endpoint:provider.endpoint,source:'last',status:'paused',paused:true,writable:true,language:'zh',
  trusted:false,providerTrusted:false,threads:14,files:14,rows:14,transfers:[],
  profiles:[{id:primary,name:'Lin',email:'lin@example.invalid'},{id:active,name:'Mei',email:'mei@example.invalid'}],
  catalog:{accounts:[],providers:[provider],incomplete:false},
  trusts:[{id:'original',title:'',provider:'openai',active:primary,primary,rule:'fixed'}],
}
const trusted = {...apiState,providerTrusted:true,catalog:{accounts:[],providers:[{...provider,trusted:true}],incomplete:false}}
const commands = (page:Page) => page.evaluate(() => (window as any).calls.filter((s:string) => !s.startsWith('status/')))
const primaryButton = (page:Page) => page.locator('.dialog-foot .action.primary')
async function fits(page:Page) {
  const dialog = page.getByRole('dialog')
  await expect(primaryButton(page)).toBeInViewport({ratio:1})
  expect(await dialog.evaluate(el => {
    const b=el.getBoundingClientRect()
    return b.top >= -1 && b.bottom <= innerHeight+1 && [...el.querySelectorAll('.dialog-scroll,.row,.dialog-foot')].every(
      e=>e.scrollWidth<=e.clientWidth+1 && e.clientHeight > 0)
  })).toBe(true)
}
async function openSettings(page:Page,title:string) {
  const nav=page.getByRole('navigation').getByRole('button',{name:'设置',exact:true})
  await expect(page.locator('#menuToggle').or(nav).first()).toBeAttached()
  if (!await nav.isVisible()) await page.locator('#menuToggle').click()
  await nav.click()
  await page.getByRole('button',{name:new RegExp(title)}).first().click()
}

test('api approval has no sync side effects and ownership is a separate action',async({page},info)=>{
  await desktop(page,apiState)
  await page.getByRole('button',{name:'核对 API 服务商'}).click()
  await expect(page.getByRole('dialog')).toContainText('不会迁移会话')
  await fits(page)
  await page.screenshot({path:info.outputPath('approval.png')})
  await primaryButton(page).click()
  await expect(page.getByText('确认会话归属')).toBeVisible()
  expect(await commands(page)).toEqual(['trustProvider/'+provider.key])
  await page.getByRole('button',{name:'查看同步目标'}).click()
  await expect(primaryButton(page)).toHaveText('授权并同步')
  await expect(page.locator('.relay-warning')).toBeInViewport({ratio:1})
  await primaryButton(page).click()
  expect(await commands(page)).toEqual(['trustProvider/'+provider.key,'preview/','confirm/once'])
})

test('api directory can show a trusted provider for a different owner and revoke separately',async({page},info)=>{
  await page.setViewportSize({width:700,height:660})
  await desktop(page,{...trusted,catalog:{...trusted.catalog,accounts:[{key:'A'.repeat(43),name:'Lin',email:'lin@example.invalid',
    primary:true,selectable:true,current:false,trusted:true,label:primary}],providers:[...trusted.catalog.providers,
    {...provider,key:'Q'.repeat(43),name:'Lake API',current:false,endpoint:'https://lake.example/v1'}]}})
  await openSettings(page,'账号与 API 服务商')
  const row=page.locator('.api-row').first()
  await expect(row).toContainText('已信任')
  await expect(row).toContainText('当前归属待授权')
  await expect(page.locator('.api-row').last().locator('button')).toHaveCount(0)
  await fits(page)
  await page.screenshot({path:info.outputPath('catalog.png')})
  await row.getByRole('button',{name:'管理'}).click()
  await expect(page.getByRole('dialog')).toContainText('所有会话归属和迁移授权')
  await primaryButton(page).click()
  await expect(row).toContainText('未信任')
  expect(await commands(page)).toEqual(['revokeProvider/'+provider.key])
})

for (const language of ['zh','en'] as const) {
  test('api compact transfer consent is separate, visible and resets on cancel '+language,async({page},info)=>{
    const zh=language==='zh'
    await desktop(page,{...trusted,language,transfers:[pair,{...pair,from:'',count:1,reusable:false}]})
    const review=page.getByRole('button',{name:zh?'查看同步目标':'Review sync target'})
    await review.click()
    await expect(primaryButton(page)).toHaveText(zh?'仅授权归属':'Approve ownership only')
    await expect(page.locator('.relay-warning')).toBeInViewport({ratio:1})
    await fits(page)
    await page.screenshot({path:info.outputPath('owner-'+language+'.png')})
    await primaryButton(page).click()
    await expect(page.getByRole('dialog')).toHaveCount(0)
    expect(await commands(page)).toEqual(['preview/','approveOwnership/once'])
    await review.click()
    const consent=page.getByRole('checkbox')
    await expect(consent).not.toBeChecked()
    await expect(primaryButton(page)).toBeDisabled()
    await expect(page.locator('.transfer').first()).toContainText('Lin')
    await expect(page.locator('.transfer').first()).toContainText('Mei')
    await expect(page.locator('.transfer').last()).toContainText(zh?'仅授权本次':'approve once')
    await expect(page.locator('.relay-warning')).toBeInViewport({ratio:1})
    await fits(page)
    await page.screenshot({path:info.outputPath('transfer-'+language+'.png')})
    await consent.check()
    await expect(primaryButton(page)).toBeEnabled()
    await page.getByRole('button',{name:zh?'取消':'Cancel',exact:true}).click()
    await review.click()
    await expect(consent).not.toBeChecked()
    await expect(primaryButton(page)).toBeDisabled()
    await consent.check()
    await primaryButton(page).click()
    expect(await commands(page)).toEqual(['preview/','approveOwnership/once','preview/','cancel/','preview/','confirmTransfer/once'])
  })
}

test('api changed provider disables the open decision and accepts no stale grant',async({page})=>{
  await desktop(page,apiState)
  await page.getByRole('button',{name:'核对 API 服务商'}).click()
  await page.evaluate(()=>(window as any).pushSnapshot({catalog:{accounts:[],providers:[],incomplete:true}}))
  await expect(primaryButton(page)).toBeDisabled()
  await expect(page.getByRole('alert')).toContainText('服务商配置已变更')
  expect(await commands(page)).toEqual([])
})

test('api owner and provider remain when revoking only transfers',async({page})=>{
  await desktop(page,{...trusted,currentTrust:'target',trusted:true,trusts:[{id:'target',title:'',active,primary,
    provider:'custom',providerName:provider.name,endpoint:provider.endpoint,rule:'fixed',transferCount:2,current:true}]})
  await openSettings(page,'已信任的同步目标')
  await expect(page.locator('.trust-account')).toContainText('Mei')
  await page.locator('.row-menu-trigger').click()
  await page.getByText('撤销信任',{exact:true}).click()
  await page.getByRole('checkbox').check()
  await expect(primaryButton(page)).toHaveText('仅撤销迁移授权')
  await fits(page)
  await primaryButton(page).click()
  expect(await commands(page)).toEqual(['revokeTransfers/target'])
})

test('api split approvals and transfer records reject malformed IPC data',()=>{
  expect(isSnapshot({...trusted,transfers:[pair]})).toBe(true)
  for (const delta of [{from:''},{to:''},{count:0},{count:-1},{count:1.2},{reusable:1}]) {
    expect(isSnapshot({...trusted,transfers:[{...pair,...delta}]})).toBe(false)
  }
  expect(isSnapshot({...trusted,providerTrusted:1})).toBe(false)
  expect(isSnapshot({...trusted,catalog:{...trusted.catalog,providers:[{...provider,authorized:true}]}})).toBe(false)
  expect(isSnapshot({...trusted,trusts:[{...trusted.trusts[0],transferCount:-1}]})).toBe(false)
})
