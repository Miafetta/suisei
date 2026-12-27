import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
import {copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs'
import {join} from 'node:path'

const json = file => JSON.parse(readFileSync(file, 'utf8'))
export function version(tag, channel = process.env.SUISEI_CHANNEL) {
  const pkg = json('package.json')
  const lock = json('package-lock.json')
  const conf = json('src-tauri/tauri.conf.json')
  const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8')
  const crates = readFileSync('src-tauri/Cargo.lock', 'utf8')
  assert.match(pkg.version, /^\d+\.\d+\.\d+$/)
  for (const p of [pkg,lock,lock.packages['']]) {
    assert.equal(p.name, 'suisei')
    assert.equal(p.version, pkg.version)
  }
  for (const data of [cargo, crates]) {
    assert.equal(data.match(/^name = "suisei"\r?\nversion = "([^"]+)"/m)?.[1], pkg.version)
  }
  assert.equal(conf.version, pkg.version)
  assert.equal(conf.productName, 'Suisei')
  assert.equal(conf.mainBinaryName, conf.productName)
  assert.equal(conf.identifier, 'app.suisei.desktop')
  assert.deepEqual(conf.bundle.targets, ['nsis','dmg'])
  if (tag !== undefined) {
    const base = 'v' + pkg.version
    if (channel === 'preview') {
      assert(tag.startsWith(base) && /^-preview\.[1-9]\d*$/.test(tag.slice(base.length)))
    } else assert.equal(tag, base)
  }
  return pkg.version
}

export function filename(bundle, v) {
  assert(['nsis','dmg'].includes(bundle))
  return 'Suisei-' + v + (bundle === 'nsis' ? '-windows-x64-setup.exe' : '-macos-arm64.dmg')
}

export function checksum(path, name) {
  const data = readFileSync(path)
  assert(data.length > 0)
  return createHash('sha256').update(data).digest('hex') + '  ' + name + '\n'
}

// Approval belongs to the reviewed artwork and disclosures, never a version number.
export function assetDigest() {
  const paths = ['src/components/BrandMark.vue','src/components/ProviderIcon.vue','src/components/StatusArt.vue',
    'docs/THIRD_PARTY_NOTICES.md','LICENSE']
  for (const dir of ['src-tauri/icons','docs/assets']) {
    for (const name of readdirSync(dir)) paths.push(dir + '/' + name)
  }
  const digest = createHash('sha256')
  for (const path of paths.sort()) {
    const data = readFileSync(path)
    const bytes = /\.(vue|md|svg)$/.test(path) || path === 'LICENSE' ? data.toString().replaceAll('\r\n','\n') : data
    digest.update(path + '\0').update(createHash('sha256').update(bytes).digest())
  }
  return digest.digest('hex')
}

export function checkClearance(approved) {
  assert(approved && approved === assetDigest(), 'Asset and brand review required. See docs/ASSETS.md.')
}

export function macSigning(channel, mode = 'ad-hoc') {
  assert(['test','preview','stable'].includes(channel), 'Unknown release channel')
  assert(mode === 'ad-hoc' || (mode === 'developer-id' && channel === 'stable'),
    'Use ad-hoc for tests and previews. Developer ID is only available for stable.')
  return mode
}

export function windowsSigning(channel, mode = 'unsigned') {
  assert(['test','preview','stable'].includes(channel), 'Unknown release channel')
  assert(mode === 'unsigned' || (channel === 'stable' && mode === 'authenticode'),
    'Authenticode requires an explicit stable release')
  return mode
}

export function releaseNotes(channel, mode, windowsMode) {
  assert(['preview','stable'].includes(channel))
  const developer = macSigning(channel,mode) === 'developer-id'
  const windows = windowsSigning(channel, windowsMode) === 'authenticode'
    ? '已验证签名及时间戳 / Authenticode signature and timestamp verified'
    : '安装包和应用均未签名，Windows 可能阻止运行。 / Unsigned installer and app. Windows may block execution.'
  const mac = developer
    ? 'Developer ID 签名，已公证 / Developer ID signed and notarized'
    : '应用采用临时签名，DMG 未签名，未经 Apple 公证。macOS 可能阻止打开。 / Ad-hoc app signature, unsigned DMG, no Apple notarization. macOS may block launch.'
  return [
    '## 签名状态 / Signing status', '',
    '- **Windows x64** — ' + windows,
    '- **macOS ARM64** — ' + mac, '',
    readFileSync('docs/RELEASE_NOTES.md', 'utf8'),
  ].join('\n')
}

export function takeSigningEnv(env, stage, win, mode = 'ad-hoc') {
  const developer = !win && stage === 'bundle' && mode === 'developer-id'
  for (const key of ['APPLE_ID','APPLE_PASSWORD','APPLE_PRIVATE_KEY','APPLE_CERTIFICATE','APPLE_CERTIFICATE_PASSWORD',
    'P12_BASE64','P12_PASSWORD','WINDOWS_CERTIFICATE','WINDOWS_PASSWORD']) {
    assert(!env[key], 'Unexpected credential in build environment')
  }
  const signing = {}
  for (const key of ['APPLE_API_KEY','APPLE_API_ISSUER','APPLE_API_KEY_PATH']) {
    if (env[key]) {
      assert(developer, 'API credentials are only allowed for Developer ID signing')
      signing[key] = env[key]
      delete env[key]
    }
  }
  if (developer) assert.equal(Object.keys(signing).length, 3)
  else if (!win) assert(!env.APPLE_SIGNING_IDENTITY && !env.APPLE_TEAM_ID, 'Unexpected Apple signing configuration')
  return signing
}

export function assemble(input, output, v) {
  const files = ['nsis','dmg'].map(platform => {
    const folder = join(input, 'suisei-' + platform)
    const name = filename(platform, v)
    assert.deepEqual(readdirSync(folder).sort(), ['SHA256SUMS',name])
    const digest = checksum(join(folder, name), name)
    assert.equal(readFileSync(join(folder, 'SHA256SUMS'), 'utf8'), digest)
    return {folder,name,digest}
  })
  mkdirSync(output)
  for (const {folder,name,digest} of files) {
    copyFileSync(join(folder,name), join(output,name))
    assert.equal(checksum(join(output,name),name),digest)
  }
  writeFileSync(join(output, 'SHA256SUMS'), files.map(f => f.digest).join(''))
}

if (import.meta.main) {
  const [action,tag] = process.argv.slice(2)
  if (action === 'assets') {
    console.log(assetDigest())
    process.exit(0)
  }
  assert(tag && ['check','assemble','clearance','notes'].includes(action))
  const channel = process.env.SUISEI_CHANNEL
  assert(['preview','stable'].includes(channel))
  const mode = macSigning(channel,process.env.SUISEI_MACOS_SIGNING)
  const windows = windowsSigning(channel,process.env.SUISEI_WINDOWS_SIGNING)
  const v = version(tag)
  if (action === 'clearance') checkClearance(process.env.SUISEI_ASSETS_SHA256)
  if (action === 'assemble') assemble('incoming','release',v)
  if (action === 'notes') process.stdout.write(releaseNotes(channel, mode, windows))
  else console.log('Suisei', v, action, 'OK')
}
