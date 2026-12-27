import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmdirSync, unlinkSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

import assert from 'node:assert/strict'
import {checksum, filename, macSigning, takeSigningEnv, version, windowsSigning} from './release.mjs'

const bundle = process.argv[2]
if (!['nsis', 'dmg'].includes(bundle)) throw new Error('Expected nsis or dmg')
process.chdir(join(import.meta.dirname, '..'))
const win = bundle === 'nsis'
assert.equal(process.platform, win ? 'win32' : 'darwin')
assert.equal(process.arch, win ? 'x64' : 'arm64')
const channel = process.env.SUISEI_CHANNEL ?? 'test'
assert(['test','preview','stable'].includes(channel))
const v = version(process.env.SUISEI_TAG)
const stage = process.argv[3] ?? 'all'
assert(['compile','bundle'].includes(stage) || (stage === 'all' && channel !== 'stable'))
const mode = macSigning(channel, process.env.SUISEI_MACOS_SIGNING)
const windows = windowsSigning(channel, process.env.SUISEI_WINDOWS_SIGNING)
const signWindows = win && stage === 'bundle' && windows === 'authenticode'
if (!signWindows) assert(!process.env.WINDOWS_THUMBPRINT, 'Unexpected Windows certificate')
const signingEnv = takeSigningEnv(process.env, stage, win, mode)
const host = execFileSync('rustc', ['-vV'], {encoding:'utf8'}).match(/^host: (\S+)/m)?.[1]
assert.match(host, win ? /^x86_64-pc-windows-(msvc|gnu)$/ : /^aarch64-apple-darwin$/)
const config = []
if (stage === 'bundle') {
  const build = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).build
  assert(!build.beforeBundleCommand, 'Signing must not run a custom hook')
  const {WINDOWS_THUMBPRINT: thumbprint, APPLE_SIGNING_IDENTITY: identity} = process.env
  if (signWindows) assert.match(thumbprint, /^[0-9A-F]{40}$/i)
  if (!win && mode === 'developer-id') {
    assert.match(identity, /^Developer ID Application: .+/)
    assert(process.env.APPLE_TEAM_ID)
  }
  const signing = win ? {windows: {
    certificateThumbprint: thumbprint, digestAlgorithm: 'sha256', timestampUrl: 'http://timestamp.digicert.com', tsp: true,
  }} : {macOS: {signingIdentity: mode === 'developer-id' ? identity : '-'}}
  if (signWindows || !win) config.push('--config', JSON.stringify({bundle: signing}))
}
const { target_directory: target } = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--no-deps', '--format-version', '1', '--manifest-path', 'src-tauri/Cargo.toml',
]))
const roots = [
  [homedir(), 'home'],
  [tmpdir(), 'temp'],
  [process.cwd(), 'project'],
  [resolve(process.env.CARGO_HOME || join(homedir(), '.cargo')), 'cargo'],
  [execFileSync('rustc', ['--print', 'sysroot'], { encoding: 'utf8' }).trim(), 'rust'],
  [target, 'target'],
]

// rustc uses the last matching prefix, so nested paths must come last.
const flags = process.env.CARGO_ENCODED_RUSTFLAGS ?? process.env.RUSTFLAGS?.split(' ').filter(Boolean).join('\x1f')
const remaps = roots.sort(([a], [b]) => a.length - b.length)
  .map(([dir, name]) => `--remap-path-prefix=${dir}=/build/${name}`)
process.env.CARGO_ENCODED_RUSTFLAGS = [flags, ...remaps].filter(Boolean).join('\x1f')
const cli = 'node_modules/@tauri-apps/cli/tauri.js'
if (stage === 'bundle') {
  execFileSync(process.execPath, [cli, 'bundle', '--bundles', bundle, ...config],
    {stdio:'inherit', env:{...process.env, ...signingEnv}})
} else {
  const options = stage === 'compile' ? ['--no-bundle'] : ['--bundles', bundle]
  execFileSync(process.execPath, [cli, 'build', '--ci', ...options, '--', '--locked'], {stdio:'inherit'})
  if (stage === 'compile') process.exit(0)
}

const directory = join(target, 'release', 'bundle', bundle)
const installer = join(directory, 'Suisei_' + v + (win ? '_x64-setup.exe' : '_aarch64.dmg'))
const temp = mkdtempSync(join(tmpdir(), 'suisei-'))
const app = join(temp, win ? 'Suisei.exe' : 'Suisei')
if (win) {
  execFileSync('7z', ['t', installer], {stdio:'inherit'})
  const list = execFileSync('7z', ['l', '-slt', installer], {encoding:'utf8'})
  assert.match(list, /^Type = Nsis\r?$/m)
  for (const [entry,source] of [['LICENSE.txt','LICENSE'],['THIRD_PARTY_LICENSES.txt','docs/THIRD_PARTY_LICENSES.txt']]) {
    const data = execFileSync('7z',['x','-so',installer,entry],{maxBuffer:16 * 1024 * 1024})
    assert(data.equals(readFileSync(source)), 'Missing or mismatched license file')
  }
  assert.equal(list.match(/^Path = Suisei\.exe\r?$/gm)?.length, 1)
  const binary = execFileSync('7z', ['x', '-so', installer, 'Suisei.exe'], {maxBuffer:128 * 1024 * 1024})
  assert.equal(binary.readUInt16LE(0), 0x5a4d)
  const pe = binary.readUInt32LE(60)
  assert.equal(binary.readUInt32LE(pe), 0x4550)
  assert.equal(binary.readUInt16LE(pe + 4), 0x8664)
  assert.equal(binary.readUInt16LE(pe + 24), 0x20b)
  writeFileSync(app, binary, {flag:'wx'})
  execFileSync('pwsh', ['-NoProfile','-File','scripts/verify-windows.ps1',installer,app,v], {stdio:'inherit'})
} else {
  execFileSync('bash', ['scripts/verify-macos.sh',installer,v,app],
    {stdio:'inherit', env:{...process.env, ...signingEnv, SUISEI_MACOS_SIGNING:mode}})
}
const binary = readFileSync(app)
unlinkSync(app)
rmdirSync(temp)
const prefixes = [...roots.map(([dir]) => dir), '\\Users\\', '/Users/']
for (const dir of prefixes) {
  for (const prefix of new Set([dir, dir.replaceAll('\\', '/'), dir.replaceAll('\\', '\\\\')])) {
    if (binary.includes(prefix) || binary.includes(Buffer.from(prefix, 'utf16le'))) {
      throw new Error('Local build path in application binary')
    }
  }
}
console.log('Application build paths checked')

const name = filename(bundle, v)
const out = join('release', name)
mkdirSync('release', {recursive:true})
copyFileSync(installer, out)
const line = checksum(out, name)
assert.equal(checksum(installer, name), line)
writeFileSync('release/SHA256SUMS', line)
process.stdout.write(line)
