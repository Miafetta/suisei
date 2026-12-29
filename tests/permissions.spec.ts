import {expect, test, type Page} from '@playwright/test'
import {emptySnapshot, isSnapshot, type WireSnapshot} from '../src/contract'
import {desktop} from './fixtures/desktop'

test.use({reducedMotion:'reduce', viewport:{width:540,height:480}})

const primary = 'user-First1 · ws-Archi1'
const provider = {key:'P'.repeat(43),name:'Tide API',endpoint:'https://tide.example/v1',
  available:true,current:true,trusted:false,authorized:false}
const apiState:WireSnapshot = {
  ...emptySnapshot, provider:'custom', providerName:provider.name,
  endpoint:provider.endpoint,status:'paused',paused:true,writable:true,language:'zh',
  trusted:false,providerTrusted:false,threads:14,files:14,rows:14,
  catalog:{accounts:[],providers:[provider],incomplete:false},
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

test('api approval has no sync side effects and sync authorization is a separate action',async({page},info)=>{
  await desktop(page,apiState)
  await page.getByRole('button',{name:'核对 API 服务商'}).click()
  await expect(page.getByRole('dialog')).toContainText('不会迁移会话')
  await fits(page)
  await page.screenshot({path:info.outputPath('approval.png')})
  await primaryButton(page).click()
  await expect(page.getByText('确认中转站同步目标')).toBeVisible()
  expect(await commands(page)).toEqual(['trustProvider/'+provider.key])
  await page.getByRole('button',{name:'查看同步目标'}).click()
  await expect(primaryButton(page)).toHaveText('授权并同步')
  await expect(page.locator('.relay-warning')).toBeInViewport({ratio:1})
  await primaryButton(page).click()
  expect(await commands(page)).toEqual(['trustProvider/'+provider.key,'preview/','confirm/once'])
})

test('api directory can show a trusted provider without sync approval and revoke separately',async({page},info)=>{
  await page.setViewportSize({width:700,height:660})
  await desktop(page,{...trusted,catalog:{...trusted.catalog,accounts:[{key:'A'.repeat(43),name:'Lin',email:'lin@example.invalid',
    primary:true,selectable:true,current:false,trusted:true,label:primary}],providers:[...trusted.catalog.providers,
    {...provider,key:'Q'.repeat(43),name:'Lake API',current:false,endpoint:'https://lake.example/v1'}]}})
  await openSettings(page,'账号与 API 服务商')
  const row=page.locator('.api-row').first()
  await expect(row).toContainText('已信任')
  await expect(row).toContainText('当前归档规则下尚未授权同步')
  await expect(page.locator('.api-row').last().locator('button')).toHaveCount(0)
  await fits(page)
  await page.screenshot({path:info.outputPath('catalog.png')})
  await row.getByRole('button',{name:'管理'}).click()
  await expect(page.getByRole('dialog')).toContainText('所有同步目标')
  await primaryButton(page).click()
  await expect(row).toContainText('未信任')
  expect(await commands(page)).toEqual(['revokeProvider/'+provider.key])
})

for (const language of ['zh','en'] as const) {
  test('api relay sync without accounts or direction prompts '+language,async({page},info)=>{
    const zh=language==='zh'
    await desktop(page,{...trusted,language})
    const review=page.getByRole('button',{name:zh?'查看同步目标':'Review sync target'})
    await expect(page.locator('.routes')).toContainText(zh?'保留原有归属':'Keep original ownership')
    await review.click()
    const dialog=page.getByRole('dialog')
    await expect(dialog.getByRole('radio',{name:zh?'固定到 OpenAI':'Keep on OpenAI'})).toBeChecked()
    await expect(dialog.getByRole('checkbox')).toHaveCount(0)
    await expect(primaryButton(page)).toHaveText(zh?'授权并同步':'Approve and sync')
    await expect(page.locator('.relay-warning')).toBeInViewport({ratio:1})
    await fits(page)
    await page.screenshot({path:info.outputPath('relay-'+language+'.png')})
    await page.getByRole('button',{name:zh?'取消':'Cancel',exact:true}).click()
    await review.click()
    await primaryButton(page).click()
    expect(await commands(page)).toEqual(['preview/','cancel/','preview/','confirm/once'])
  })
}

test('existing OpenAI targets do not lock a new relay to the account archive rule',async({page})=>{
  await desktop(page,{...trusted,primary,trusts:[{id:'official',title:'',provider:'openai',primary,active:primary,rule:'fixed'}]})
  await page.getByRole('button',{name:'查看同步目标'}).click()
  const follow=page.getByRole('radio',{name:'跟随未归档会话'})
  await follow.click()
  await expect(follow).toBeChecked()
  await expect(page.getByRole('dialog')).not.toContainText(primary)
  await primaryButton(page).click()
  expect(await commands(page)).toEqual(['preview/','previewRule/follow','confirm/once'])
})

test('api changed provider disables the open decision and accepts no stale grant',async({page})=>{
  await desktop(page,apiState)
  await page.getByRole('button',{name:'核对 API 服务商'}).click()
  await page.evaluate(()=>(window as any).pushSnapshot({catalog:{accounts:[],providers:[],incomplete:true}}))
  await expect(primaryButton(page)).toBeDisabled()
  await expect(page.getByRole('alert')).toContainText('服务商配置已变更')
  expect(await commands(page)).toEqual([])
})

test('api target revocation keeps the provider and hides legacy account labels',async({page})=>{
  await desktop(page,{...trusted,currentTrust:'target',trusted:true,trusts:[{id:'target',title:'',active:primary,primary,
    provider:'custom',providerName:provider.name,endpoint:provider.endpoint,rule:'fixed',current:true}]})
  await openSettings(page,'已信任的同步目标')
  await expect(page.locator('.trust-account')).toHaveCount(0)
  await page.locator('.row-menu-trigger').click()
  await page.getByText('撤销信任',{exact:true}).click()
  await expect(page.getByRole('checkbox')).toHaveCount(0)
  await expect(page.getByRole('dialog')).toContainText('服务商仍受信任')
  await fits(page)
  await primaryButton(page).click()
  expect(await commands(page)).toEqual(['revoke/target'])
})

test('api provider and sync approvals reject malformed IPC data',()=>{
  expect(isSnapshot(trusted)).toBe(true)
  expect(isSnapshot({...trusted,providerTrusted:1})).toBe(false)
  for (const authorized of [1,true]) {
    expect(isSnapshot({...trusted,catalog:{...trusted.catalog,providers:[{...provider,authorized}]}})).toBe(false)
  }
})
