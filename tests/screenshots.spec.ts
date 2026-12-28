import {test, expect} from '@playwright/test'
import {desktop} from './fixtures/desktop'
import {emptySnapshot} from '../src/contract'

test.use({timezoneId: 'Asia/Shanghai', reducedMotion: 'reduce', colorScheme: 'light'})

test('upgrades the old appearance preference once and respects subsequent choices', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('codex-sync-appearance', 'dark'))
  await desktop(page)
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
  expect(await page.evaluate(() => localStorage.getItem('suisei-appearance'))).toBe('dark')
  await page.evaluate(() => localStorage.setItem('suisei-appearance','light'))
  await page.reload()
  await expect(page.locator('html')).toHaveAttribute('data-theme','light')
})

for (const language of ['zh','en'] as const) {
  test('synthetic screenshots / ' + language, async ({page}) => {
    const zh = language === 'zh'
    const primary = {id:'user-SAMPLE-A · ws-SAMPLE-A', name:zh ? '账号 A' : 'Account A', email:'a@example.invalid'}
    const current = {id:'user-SAMPLE-B · ws-SAMPLE-B', name:zh ? '账号 B' : 'Account B', email:'b@example.invalid'}
    const entries = [5, 12, 8, 2, 7].map((files, i) => ({
      id: String(i + 1).repeat(32), completed: Date.parse('2026-06-08T14:32:14+08:00') - i * 86400000,
      files, rows: files, bytes: files * 1815000,
    }))
    await page.clock.setFixedTime(new Date('2026-06-08T14:34:00+08:00'))
    await desktop(page, {
      language, status:'paused', paused:true, trusted:false, followArchived:false, currentTrust:'ownership',
      transfers:[{from:primary.id,to:current.id,count:12,reusable:true}],
      trusts:[{id:'ownership',title:'',provider:'openai',primary:primary.id,active:current.id,rule:'fixed',current:true}],
      threads:12, archives:0, busy:0, files:12, rows:12,
      provider:'openai', providerName:'OpenAI', source:'current', endpoint:'',
      login:current.id, primary:primary.id, active:current.id, profiles:[primary,current],
      lastSync:'2026-06-08 14:32:14', retention:30,
      backup:{...emptySnapshot.backup, entries, completedCount:entries.length, free:65980000000,
        bytes:entries.reduce((total, e) => total + e.bytes, 0)},
    })
    const capture = async (view: string) => {
      await page.evaluate(() => document.fonts.ready)
      if (process.env.SUISEI_SCREENSHOTS === '1') {
        await page.screenshot({path:'docs/assets/' + view + '-' + language + '.png', animations:'disabled'})
      }
    }
    await expect(page).toHaveTitle('Suisei')
    await expect(page.locator('html')).toHaveAttribute('lang',zh ? 'zh-CN' : 'en')
    await page.getByRole('button',{name:zh ? '查看同步目标' : 'Review sync target'}).click()
    const dialog = page.getByRole('dialog')
    const confirm = dialog.getByRole('button',{name:zh ? '确认迁移并同步' : 'Approve and sync',exact:true})
    await expect(confirm).toBeDisabled()
    await dialog.getByRole('checkbox').check()
    await expect(dialog).toContainText(current.email)
    await expect(dialog).toContainText(primary.email)
    await expect(dialog.locator('.impact')).toContainText('12')
    await expect(confirm).toBeEnabled()
    await capture('preview')
    await confirm.click()
    await expect(dialog).toHaveCount(0)
    await expect(page.getByText(zh ? '会话已同步' : 'Sessions are up to date',{exact:true})).toBeVisible()
    const routes = page.locator('.routes .row')
    const route = (label: string) => routes.filter({has:page.getByText(label,{exact:true})})
    await expect(route(zh ? '未归档会话' : 'Unarchived sessions')).toContainText(current.email)
    await expect(route(zh ? '已归档会话' : 'Archived sessions')).toContainText(primary.email)
    await expect(page.locator('#toast')).toBeVisible()
    await capture('overview')
    await page.getByRole('navigation').getByRole('button',{name:zh ? '备份管理' : 'Backups',exact:true}).click()
    await expect(page.getByText(/14:32/).first()).toBeVisible()
    if (process.env.SUISEI_SCREENSHOTS === '1') await expect(page.locator('#toast')).toHaveCount(0)
    await capture('backups')
  })
}
