// This starts the packaged application. Never run on a developer's desktop or self-hosted runner.
import assert from 'node:assert/strict'
import {execFileSync, spawn, spawnSync} from 'node:child_process'
import {once} from 'node:events'
import {lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, writeFileSync} from 'node:fs'
import {homedir} from 'node:os'
import {join, resolve} from 'node:path'
import {setTimeout as delay} from 'node:timers/promises'
import {checksum, filename, version} from '../scripts/release.mjs'

const env = process.env
assert(env.GITHUB_ACTIONS === 'true' && env.SUISEI_RUNNER === 'github-hosted' && env.RUNNER_TEMP)
assert(!env.CODEX_HOME && !env.CC_SWITCH_HOME && !env.SUISEI_CHANNEL)
const win = process.platform === 'win32'
assert(win || process.platform === 'darwin')
const root = win ? env.LOCALAPPDATA : join(homedir(),'Library/Application Support')
const legacy = join(root,'app.codexprovidersync.desktop')
const current = join(root,'app.suisei.desktop')
const exists = path => Boolean(lstatSync(path,{throwIfNoEntry:false}))
for (const path of [legacy,current,join(homedir(),'.codex'),join(homedir(),'.cc-switch')]) {
  assert(!exists(path), 'Expected a fresh hosted runner')
}
const name = filename(win ? 'nsis' : 'dmg',version())
const pkg = resolve('release',name)
const digest = readFileSync('release/SHA256SUMS','utf8')
assert.equal(checksum(pkg,name),digest)
const tmp = mkdtempSync(join(realpathSync(env.RUNNER_TEMP),'suisei-install-'))
const app = join(tmp,win ? 'Suisei' : 'Suisei.app')
const exe = join(app,win ? 'Suisei.exe' : 'Contents/MacOS/Suisei')
const options = {timeout:90000,encoding:'utf8',windowsHide:true}
const run = (file,...args) => execFileSync(file,args,options)
const settings = join(legacy,'settings.json')
const read = () => JSON.parse(readFileSync(settings,'utf8'))

async function until(ready) {
  for (let n = 0; n < 240; n++) {
    if (ready()) return
    await delay(200)
  }
  throw new Error('Timed out waiting for installed application')
}

function install() {
  assert(!exists(exe))
  console.log('Installing verified test package')
  if (win) {
    run(pkg,'/S','/D='+app)
    const original = execFileSync('7z',['x','-so',pkg,'Suisei.exe'],{timeout:30000,maxBuffer:128*1024*1024})
    assert(readFileSync(exe).equals(original))
  } else {
    const mount = mkdtempSync(join(tmp,'volume-'))
    run('hdiutil','attach','-readonly','-nobrowse','-noautoopen','-mountpoint',mount,pkg)
    try {
      run('ditto',join(mount,'Suisei.app'),app)
    } finally {
      run('hdiutil','detach',mount)
    }
    run('codesign','--verify','--deep','--strict',app)
    const libraries = run('otool','-L',exe).trim().split('\n').slice(1).map(s => s.trim().split(' (')[0])
    assert(libraries.length && libraries.every(p => p.startsWith('/System/Library/') || p.startsWith('/usr/lib/')))
    console.log('Linked system libraries:', libraries.join(', '))
  }
}

async function uninstall(attempt) {
  console.log('Checking retained settings after removal',attempt)
  const saved = readFileSync(settings)
  if (win) run(join(app,'uninstall.exe'),'/S')
  else renameSync(app,join(tmp,'removed-'+attempt+'.app'))
  await until(() => !exists(exe))
  assert(readFileSync(settings).equals(saved))
}

async function launch(upgrade) {
  console.log(upgrade ? 'Migrating synthetic v1 settings' : 'Checking restart and second instance')
  const child = spawn(exe,['--background'],{stdio:'ignore', windowsHide:true})
  const ended = once(child,'exit')
  try {
    await until(() => {
      assert.equal(child.exitCode,null,'Application exited during startup')
      const data = read()
      return data.version === 3 && !data.autostart
    })
    const data = read()
    assert.equal(data.format,'suisei/settings')
    assert.equal(data.language,'en')
    assert(data.paused && !data.mac_writes && !data.follow_archived)
    assert.equal(data.retention,0)
    assert.deepEqual(data.trusts,[])
    for (const dir of [legacy,current]) assert(exists(join(dir,'service.lock')))
    if (!upgrade) {
      const hasWebView = () => run('powershell.exe','-NoProfile','-NonInteractive','-Command',
        `[bool](Get-CimInstance Win32_Process -Filter "ParentProcessId=${child.pid} AND Name='msedgewebview2.exe'" -ErrorAction Stop)`
      ).trim() === 'True'
      if (win) assert(!hasWebView(), 'Background startup created WebView2')
      run(exe)
      if (win) await until(hasWebView)
      else await delay(500)
      assert.equal(child.exitCode,null,'Second launch displaced the original process')
    }
  } finally {
    // Interrupt only our own disposable process, including the upgrade confirmation.
    if (child.exitCode === null) child.kill()
    await ended
  }
}

if (win) {
  const conflict = mkdtempSync(join(tmp,'legacy-'))
  const marker = join(conflict,'codex-provider-sync.exe')
  writeFileSync(marker,'synthetic marker')
  const blocked = spawnSync(pkg,['/S','/D='+conflict],options)
  assert(!blocked.error && blocked.status !== 0 && !exists(join(conflict,'Suisei.exe')))
  assert.equal(readFileSync(marker,'utf8'),'synthetic marker')
  console.log('Legacy program conflict rejected')
}
mkdirSync(legacy)
writeFileSync(settings,JSON.stringify({
  version:1, language:'en', paused:false, autostart:true, mac_writes:true, follow_archived:true,
  retention:7, trusts:[{id:'synthetic',title:'example.invalid'}], last_success:'test',
}),{flag:'wx'})
install()
await launch(true)
await uninstall(1)
// A stale preference must not enable a login item on the next launch.
writeFileSync(settings,JSON.stringify({...read(),autostart:true}))
install()
await launch(false)
await uninstall(2)
assert.equal(checksum(pkg,name),digest)
console.log('Install, v1 migration, restart, login reconciliation, second instance and data retention passed')
