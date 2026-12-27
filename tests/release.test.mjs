import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {verifiedDesktopRun} from '../scripts/verified-ci.mjs'
import {assemble, assetDigest, checkClearance, checksum, filename, macSigning, releaseNotes, takeSigningEnv, version, windowsSigning} from '../scripts/release.mjs'

const load = file => readFileSync(file, 'utf8')
const v = version()

test('Suisei version and separate release channels', () => {
  assert.equal(version('v' + v, 'stable'),v)
  assert.equal(version('v' + v + '-preview.1','preview'),v)
  for (const tag of ['main','v0.0.0','v' + v + '-preview.0','v' + v + '-preview.1/other']) {
    for (const channel of ['stable','preview']) assert.throws(() => version(tag,channel))
  }
  assert.throws(() => version('v' + v,'preview'))
  assert.throws(() => version('v' + v + '-preview.1','stable'))
  assert.throws(() => filename('msi',v))
})

test('requires exactly the two verified original byte streams', () => {
  const dir = mkdtempSync(join(tmpdir(),'suisei-test-'))
  const out = join(dir, 'release')
  const entries = []
  for (const platform of ['nsis','dmg']) {
    const folder = join(dir, 'suisei-' + platform)
    mkdirSync(folder)
    const name = filename(platform,v)
    const file = join(folder,name)
    writeFileSync(file,platform)
    const line = checksum(file,name)
    writeFileSync(join(folder,'SHA256SUMS'),line)
    entries.push(line)
    if (platform === 'nsis') assert.throws(() => assemble(dir,out,v))
    writeFileSync(file,'changed')
    assert.throws(() => assemble(dir,out,v))
    writeFileSync(file,platform)
  }
  assemble(dir,out,v)
  assert.deepEqual(readdirSync(out).sort(), ['SHA256SUMS','Suisei-' + v + '-macos-arm64.dmg','Suisei-' + v + '-windows-x64-setup.exe'])
  assert.equal(load(join(out,'SHA256SUMS')),entries.join(''))
})

test('desktop, installer and background launch share the expected identities', () => {
  const conf = JSON.parse(load('src-tauri/tauri.conf.json'))
  assert.equal(conf.app.windows[0].title, 'Suisei')
  assert.equal(conf.bundle.windows.nsis.installMode, 'currentUser')
  const hooks = load('src-tauri/' + conf.bundle.windows.nsis.installerHooks)
  assert.match(hooks, /NSIS_HOOK_PREINSTALL/)
  assert.match(hooks, /Uninstall\\Codex Provider Sync/)
  for (const root of ['HKCU','HKLM']) {
    for (const old of ['Codex Provider Sync','codex-provider-sync']) {
      assert(hooks.includes('ReadRegStr') && hooks.includes(root + ' "Software\\Microsoft\\Windows\\CurrentVersion\\Run" "' + old + '"'))
    }
  }
  assert.match(hooks, /Abort/)
  assert.doesNotMatch(hooks, /^\s*(Delete|RMDir|Exec|WriteReg|Kill)/im)
  const uninstall = hooks.split('!macro NSIS_HOOK_PREUNINSTALL')[1]
  assert.match(uninstall, /\$UpdateMode <> 1[\s\S]*\$DeleteAppDataCheckboxState = 1/)
  assert.match(uninstall, /app\.codexprovidersync\.desktop\\settings\.json/)
  assert.match(uninstall, /app\.codexprovidersync\.desktop\\backups\\\*\.\*/)
  assert.match(uninstall, /MB_DEFBUTTON2[\s\S]*\/SD IDCANCEL IDOK suisei_legacy_done[\s\S]*SetErrorLevel 1\s+Abort/)
  const desktop = load('src-tauri/src/desktop.rs')
  assert.match(desktop,/tauri_plugin_single_instance::init/)
  assert.match(desktop,/\.app_name\("Suisei"\)\s*\.arg\("--background"\)/)
  assert.match(desktop,/Library\/LaunchAgents/)
  assert.match(desktop,/Service::desktop\(home, app_dir\)/)
  assert.match(desktop,/#\[cfg\(not\(windows\)\)\]\s*let builder = builder\.plugin/)
  const login = load('src-tauri/src/desktop/login.rs')
  assert.match(login,/CURRENT_USER\.create\(RUN\)\?\.set_string/)
  assert.doesNotMatch(login,/LOCAL_MACHINE\s*\.\s*(create|options|remove|set_)/)
  assert.doesNotMatch(desktop,/autolaunch\(\)\.is_enabled\(\)\.ok\(\)/)
  assert.match(load('src-tauri/src/service/state.rs'),/app\.codexprovidersync\.desktop/)
})

test('asset approval must match the images and notices under review', () => {
  const digest = assetDigest()
  assert.match(digest, /^[a-f0-9]{64}$/)
  for (const missing of [undefined,'','true','0'.repeat(64)]) {
    assert.throws(() => checkClearance(missing))
  }
  checkClearance(digest)
})

function desktopFixture() {
  const sha = 'ab'.repeat(20)
  const repository = {id: 101, full_name: 'example/suisei'}
  const env = {
    SUISEI_CHANNEL: 'stable', GITHUB_REF_PROTECTED: 'true', GITHUB_REF: 'refs/tags/v' + v,
    GITHUB_REPOSITORY: repository.full_name, GITHUB_REPOSITORY_ID: '101', GITHUB_SHA: sha
  }
  const ok = {status: 'completed', conclusion: 'success'}
  const workflow = {id: 2, path: '.github/workflows/desktop.yml', state: 'active'}
  const run = {
    ...ok, id: 3, run_attempt: 2, workflow_id: workflow.id, path: workflow.path, event: 'push',
    head_branch: 'main', head_sha: sha, repository, head_repository: {...repository}
  }
  // Reflect the command names reported by Actions for the actual desktop test steps.
  const desktop = load(workflow.path).split('      - name: Exercise the release build')[0]
  const steps = [...desktop.matchAll(/^ +(?:- )?run: (.+)$/gm)].map(([,cmd]) => ({...ok, name: 'Run ' + cmd}))
  steps.push({...ok, name: 'Test the installed app with a synthetic profile'})
  const jobs = [['windows-2025','nsis','chromium'], ['macos-15','dmg','webkit']].map(([os,bundle,browser]) => ({
    ...ok, run_id: run.id, run_attempt: run.run_attempt, head_sha: sha, head_branch: 'main',
    runner_group_name: 'GitHub Actions', labels: [os], steps: structuredClone(steps),
    name: `desktop (${os}, ${bundle}, ${browser})`
  }))
  const tag = {sha}
  const latest = structuredClone(run)
  const page = {total_count: jobs.length, jobs}
  const runs = {total_count: 1, workflow_runs: [run]}
  const responses = {
    ['commits/' + env.GITHUB_REF]: tag,
    'actions/workflows/desktop.yml': workflow,
    ['actions/workflows/desktop.yml/runs?branch=main&event=push&head_sha=' + sha + '&per_page=1']: runs,
    'actions/runs/3/attempts/2/jobs?per_page=100': page,
    'actions/runs/3': latest
  }
  const get = path => responses[path.replace(/^repos\/example\/suisei\//, '')]
  return {env, get, tag, workflow, runs, run, page, jobs, latest}
}

test('stable releases can reuse a complete main push for the exact protected tag commit', () => {
  const {env, get} = desktopFixture()
  assert.equal(verifiedDesktopRun(env, get), 3)
  assert.equal(verifiedDesktopRun(env, () => { throw Error('API unavailable') }), null)
  assert.equal(verifiedDesktopRun(env, () => ({})), null)
})

test('untrusted, ambiguous or stale desktop evidence falls back to full tests', () => {
  for (const mutate of [
    f => f.env.SUISEI_CHANNEL = 'preview', f => f.env.GITHUB_REF_PROTECTED = 'false',
    f => f.env.GITHUB_REF = 'refs/heads/main', f => f.env.GITHUB_SHA = 'abcdef0',
    f => f.tag.sha = 'cd'.repeat(20), f => f.workflow.state = 'disabled_manually',
    f => f.run.path = '.github/workflows/release.yml', f => f.run.workflow_id++,
    f => f.runs.total_count++, f => f.runs.workflow_runs = [],
    f => f.run.head_sha = f.env.GITHUB_SHA.slice(0,39) + 'c',
    f => f.run.event = 'pull_request', f => f.run.event = 'workflow_dispatch',
    f => f.run.head_branch = 'other', f => f.run.head_repository.id++,
    f => f.run.repository.full_name = 'fork/suisei', f => f.run.status = 'in_progress',
    f => f.run.conclusion = 'failure', f => f.latest.run_attempt++, f => f.latest.conclusion = 'cancelled',
    f => f.page.total_count++, f => f.jobs.pop(), f => f.jobs[0] = f.jobs[1],
    f => f.jobs[0].run_attempt--, f => f.jobs[1].run_id++, f => f.jobs[1].head_sha = 'cd'.repeat(20),
    f => f.jobs[0].labels = ['self-hosted'], f => f.jobs[1].runner_group_name = 'Default',
    f => f.jobs[0].conclusion = 'skipped', f => f.jobs[1].conclusion = 'failure',
    f => f.jobs[0].steps.find(s => s.name === 'Run npm run test:ui').conclusion = 'skipped',
    f => f.jobs[1].steps = f.jobs[1].steps.filter(s => !s.name.startsWith('Run cargo clippy'))
  ]) {
    const fixture = desktopFixture()
    mutate(fixture)
    assert.equal(verifiedDesktopRun(fixture.env, fixture.get), null, String(mutate))
  }
})

test('signing follows protected tag and asset checks, separate from compilation', () => {
  const ci = load('.github/workflows/desktop.yml')
  const release = load('.github/workflows/release.yml')
  const sign = load('scripts/sign-macos.sh')
  const verify = load('scripts/verify-macos.sh')
  assert.doesNotMatch(ci, /secrets\.|contents: write/)
  const compile = release.indexOf('Compile without signing credentials')
  const boundary = release.indexOf('Recheck the tag')
  assert(compile > 0 && boundary > compile && boundary < release.indexOf('secrets.'))
  assert.match(release.slice(0,compile), /GITHUB_REF_PROTECTED[\s\S]*clearance[\s\S]*merge_base_commit/)
  assert.match(release.slice(boundary), /GITHUB_SHA[\s\S]*WINDOWS_CERTIFICATE[\s\S]*APPLE_PRIVATE_KEY/)
  assert.doesNotMatch(release + sign + verify, /APPLE_PASSWORD|APPLE_ID|--password\b|-P "\$P12_PASSWORD"/)
  assert.match(sign, /trap cleanup EXIT[\s\S]*unset api_key[\s\S]*dmg bundle/)
  assert.match(verify, /notarytool submit .*--key "\$APPLE_API_KEY_PATH"/)
  assert.match(verify, /cmp docs\/THIRD_PARTY_LICENSES\.txt/)
  assert.match(load('scripts/build-desktop.mjs'), /--no-bundle/)
})

test('compiler and metadata subprocesses cannot inherit signing inputs', () => {
  const api = {APPLE_API_KEY:'example', APPLE_API_ISSUER:'issuer', APPLE_API_KEY_PATH:'key.p8'}
  for (const key of ['APPLE_PASSWORD','APPLE_PRIVATE_KEY','P12_BASE64','P12_PASSWORD','WINDOWS_PASSWORD','WINDOWS_CERTIFICATE']) {
    assert.throws(() => takeSigningEnv({[key]:'synthetic'}, 'compile', false))
    assert.throws(() => takeSigningEnv({[key]:'synthetic'}, 'bundle', true))
  }
  assert.throws(() => takeSigningEnv({...api},'compile',false))
  assert.throws(() => takeSigningEnv({...api},'bundle',true))
  assert.throws(() => takeSigningEnv({APPLE_API_KEY:'example'},'bundle',false,'developer-id'))
  assert.throws(() => takeSigningEnv({...api},'bundle',false,'ad-hoc'))
  assert.throws(() => takeSigningEnv({APPLE_SIGNING_IDENTITY:'unexpected'},'bundle',false,'ad-hoc'))
  assert.throws(() => takeSigningEnv({},'bundle',false,'developer-id'))
  assert.deepEqual(takeSigningEnv({},'bundle',false,'ad-hoc'),{})
  const env = {...api, PATH:'tools'}
  assert.deepEqual(takeSigningEnv(env,'bundle',false,'developer-id'),api)
  assert.deepEqual(env,{PATH:'tools'})
})

test('Windows signing is opt-in for stable and independent of Apple signing', () => {
  const workflow = load('.github/workflows/release.yml')
  assert.match(workflow, /windows_signing:[\s\S]*?default: unsigned/)
  assert.match(workflow, /windows_signing == 'unsigned'\s+run: node scripts\/build-desktop.mjs nsis bundle/)
  assert.match(workflow, /windows_signing == 'authenticode'[\s\S]*?secrets\.WINDOWS_CERTIFICATE/)
  for (const channel of ['test','preview','stable']) {
    assert.equal(windowsSigning(channel),'unsigned')
    for (const mode of ['','auto','signed','Unsigned']) assert.throws(() => windowsSigning(channel,mode))
    if (channel !== 'stable') assert.throws(() => windowsSigning(channel,'authenticode'))
  }
  for (const mac of ['ad-hoc','developer-id']) {
    const notes = releaseNotes('stable',mac)
    assert.match(notes,/Unsigned installer and app/)
    assert.doesNotMatch(notes,/Authenticode signature and timestamp verified/)
    const signed = releaseNotes('stable',mac,'authenticode')
    assert.match(signed,/Authenticode signature and timestamp verified/)
    assert.doesNotMatch(signed,/Unsigned installer and app/)
  }
})

test('stable Mac releases explicitly distinguish ad-hoc from notarized builds', () => {
  const workflow = load('.github/workflows/release.yml')
  assert.match(workflow, /macos_signing:[\s\S]+default: ad-hoc/)
  assert.match(workflow, /macos_signing == 'ad-hoc'\s+run: node scripts\/build-desktop.mjs dmg bundle/)
  assert.match(workflow, /macos_signing == 'developer-id'[\s\S]+run: bash scripts\/sign-macos.sh/)
  assert.match(workflow, /scripts\/release.mjs notes .*suisei-notes\.md/)
  assert.equal(JSON.parse(load('src-tauri/tauri.macos.conf.json')).bundle.macOS.signingIdentity, '-')
  assert.equal(macSigning('stable'), 'ad-hoc')
  for (const channel of ['test','preview']) assert.throws(() => macSigning(channel,'developer-id'))
  for (const mode of ['auto','', 'unsigned', 'developer']) assert.throws(() => macSigning('stable',mode))
  assert.match(releaseNotes('stable','developer-id'), /Developer ID signed and notarized/)
  for (const channel of ['preview','stable']) {
    const notes = releaseNotes(channel,'ad-hoc')
    assert.match(notes, /未经 Apple 公证/)
    assert.doesNotMatch(notes, /Developer ID signed and notarized/)
    assert.match(notes, /Unsigned installer and app/)
  }
})

test('all lockfile entries have third-party notices and the installer ships them', () => {
  const notices = load('docs/THIRD_PARTY_LICENSES.txt')
  const lock = JSON.parse(load('package-lock.json'))
  for (const [key,pkg] of Object.entries(lock.packages)) {
    if (key) assert(notices.includes('npm ' + key.split('node_modules/').at(-1) + '@' + pkg.version + '\t' + pkg.license + '\t'),key)
  }
  for (const [,name,ver] of load('src-tauri/Cargo.lock').matchAll(/^name = "([^"]+)"\r?\nversion = "([^"]+)"\r?\nsource = /gm)) {
    assert(notices.includes('cargo ' + name + '@' + ver + '\t'),name)
  }
  const {resources} = JSON.parse(load('src-tauri/tauri.conf.json')).bundle
  assert.equal(resources['../LICENSE'],'LICENSE.txt')
  assert.equal(resources['../docs/THIRD_PARTY_LICENSES.txt'],'THIRD_PARTY_LICENSES.txt')
})
