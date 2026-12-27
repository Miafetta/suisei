import {execFileSync} from 'node:child_process'
import {appendFileSync} from 'node:fs'

const platforms = [
  ['windows-2025', 'nsis', 'chromium'],
  ['macos-15', 'dmg', 'webkit']
]
const requiredSteps = [
  'Run node --test tests/release.test.mjs',
  'Run ./tests/verify-windows.test.ps1',
  'Run bash tests/verify-macos.test.sh',
  'Run cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check',
  'Run npm test',
  'Run npm run test:ui',
  'Run cargo test --locked --manifest-path src-tauri/Cargo.toml',
  'Run cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings',
  'Run cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --no-default-features -- -D warnings',
  'Run cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib',
  'Test the installed app with a synthetic profile'
]

function api(path) {
  const json = execFileSync('gh', ['api', '--method', 'GET', path], {
    encoding: 'utf8', timeout: 15000, stdio: ['ignore', 'pipe', 'pipe']
  })
  return JSON.parse(json)
}

const validId = id => Number.isSafeInteger(id) && id > 0
const passed = entry => entry.status === 'completed' && entry.conclusion === 'success'

function passedOnBothPlatforms({jobs, total_count}, run) {
  if (!Array.isArray(jobs) || jobs.length !== total_count) return false
  return platforms.every(([os, bundle, browser]) => {
    const matches = jobs.filter(job => job.name === `desktop (${os}, ${bundle}, ${browser})`)
    if (matches.length !== 1) return false
    const [job] = matches
    return job.run_id === run.id && job.run_attempt === run.run_attempt &&
      job.head_sha === run.head_sha && job.head_branch === 'main' && passed(job) &&
      job.runner_group_name === 'GitHub Actions' && job.labels.length === 1 && job.labels[0] === os &&
      job.steps.every(passed) && requiredSteps.every(name => job.steps.some(step => step.name === name))
  })
}

// Only the protected tag validation job may use this hint. Never consume test artifacts.
export function verifiedDesktopRun(env, request = api) {
  const {GITHUB_REPOSITORY: repo, GITHUB_REPOSITORY_ID: id, GITHUB_REF: ref, GITHUB_SHA: sha} = env
  if (env.SUISEI_CHANNEL !== 'stable' || env.GITHUB_REF_PROTECTED !== 'true' ||
      !/^refs\/tags\/v\d+\.\d+\.\d+$/.test(ref) || !/^[0-9a-f]{40}$/.test(sha) ||
      !/^[\w.-]+\/[\w.-]+$/.test(repo) || !validId(Number(id))) return null

  const get = path => request(`repos/${repo}/${path}`)
  const sameRepo = source => source.id === Number(id) && source.full_name === repo
  try {
    if (get('commits/' + ref).sha !== sha) return null
    const workflow = get('actions/workflows/desktop.yml')
    if (!validId(workflow.id) || workflow.path !== '.github/workflows/desktop.yml' || workflow.state !== 'active') return null
    const eligible = run => run.workflow_id === workflow.id && run.path === workflow.path &&
      sameRepo(run.repository) && sameRepo(run.head_repository) && run.event === 'push' &&
      run.head_branch === 'main' && run.head_sha === sha && passed(run)

    const page = get(`actions/workflows/desktop.yml/runs?branch=main&event=push&head_sha=${sha}&per_page=1`)
    if (page.total_count !== 1 || page.workflow_runs.length !== 1) return null
    const [run] = page.workflow_runs
    if (!validId(run.id) || !validId(run.run_attempt) || !eligible(run)) return null

    // Never combine different attempts, including partial reruns of failed jobs.
    const path = 'actions/runs/' + run.id
    const jobs = get(`${path}/attempts/${run.run_attempt}/jobs?per_page=100`)
    if (!passedOnBothPlatforms(jobs, run)) return null
    const latest = get(path)
    return latest.id === run.id && latest.run_attempt === run.run_attempt && eligible(latest) ? run.id : null
  } catch {
    // An unavailable API or incomplete response must not suppress the normal tests.
    return null
  }
}

if (import.meta.main) {
  const run = verifiedDesktopRun(process.env)
  const message = run
    ? `Reusing desktop tests for ${process.env.GITHUB_SHA} from https://github.com/${process.env.GITHUB_REPOSITORY}/actions/runs/${run}`
    : 'No verifiable two-platform CI result for this commit. Running the full desktop tests.'
  console.log(message)
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, message + '\n')
  appendFileSync(process.env.GITHUB_OUTPUT, `reuse_ci=${run !== null}\n`)
}
