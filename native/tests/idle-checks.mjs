// Launch the actual scheduler twice in a new workspace with a fake Codex
// executable. No relay, interactive startup, real profiles or service access.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { spawn, spawnSync } from 'node:child_process'
import { constants, copyFile, lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { removeDeviceKeys } from './device-keys.mjs'

const host = await realpath(process.env.TOGLE_NATIVE_TEST_HOST)
const model = await realpath(process.env.TOGLE_NATIVE_TEST_GOAL_MODEL)
assert.match(path.basename(host), /^togle-native-host(?:\.exe)?$/)
assert.match(path.basename(model), /^geni-goal-fixture(?:\.exe)?$/)
const base = await realpath(tmpdir())
const prefix = 'togle-reach-fixture-'
const windows = process.platform === 'win32'

async function lines(file) {
  try { return (await readFile(file, 'utf8')).trim().split(/\r?\n/) }
  catch (error) { if (error.code === 'ENOENT') return []; throw error }
}

async function run(root, check) {
  const program = windows ? path.join(root, path.basename(host)) : host
  const endpoint = windows ? 'togle-native-fixture-' + randomUUID() : path.join(root, 'host.sock')
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(TOGLE_NATIVE_|CODEX_|OPENAI_|ANTHROPIC_|HERMES_)/i.test(key)))
  Object.assign(env, {
    TOGLE_NATIVE_DEV_DATA: root, TOGLE_NATIVE_CODEX: path.join(root, path.basename(model)),
    TOGLE_NATIVE_SHARED_FOLDER: path.join(root, 'shared'),
    TOGLE_NATIVE_FIND_AGENTS: '0', TOGLE_NATIVE_SHARE_ALL: '0',
    TOGLE_NATIVE_HEADLESS: '1', XDG_CONFIG_HOME: path.join(root, 'config')
  })
  const options = { env, cwd: root, windowsHide: true }
  const proc = spawn(program, [endpoint, 'serve'], { ...options, stdio: ['ignore', 'ignore', 'pipe'] })
  let errors = ''
  proc.stderr.on('data', data => { errors = (errors + data).slice(-1500) })
  const done = new Promise(resolve => {
    proc.once('exit', resolve)
    proc.once('error', e => { errors += e.message; resolve(-1) })
  })
  const send = op => spawnSync(program, [endpoint, op], { ...options, timeout: 5000, stdio: 'ignore' }).status === 0
  const wait = async predicate => {
    const deadline = Date.now() + 35000
    while (Date.now() < deadline) {
      assert(proc.exitCode === null && proc.pid, 'host exited ' + errors)
      if (await predicate()) return
      await delay(125)
    }
    assert.fail('host timed out ' + errors)
  }
  try {
    await wait(() => send('list'))
    await check(wait)
  } finally {
    if (proc.exitCode === null && proc.pid) send('shutdown')
    const timer = setTimeout(() => proc.kill(), 5000)
    try { assert.equal(await done, 0, errors) }
    finally { clearTimeout(timer) }
  }
}

async function exercise(mode) {
  const root = await mkdtemp(path.join(base, prefix))
  const identity = await lstat(root, { bigint: true })
  const folder = path.join(root, 'shared')
  const home = path.join(root, 'codex', 'profile-1')
  const save = (file, value) => writeFile(file, typeof value === 'string' ? value : JSON.stringify(value), { flag: 'wx' })
  const state = async () => JSON.parse(await readFile(path.join(root, 'workspace.json'), 'utf8'))
  try {
    // Both starts must see the same executable even during a local rebuild.
    await copyFile(model, path.join(root, path.basename(model)), constants.COPYFILE_EXCL)
    if (windows) await copyFile(host, path.join(root, path.basename(host)), constants.COPYFILE_EXCL)
    await mkdir(folder)
    await mkdir(home, { recursive: true })
    await save(path.join(root, 'allow-goal-fixture'), 'local-only')
    await save(path.join(home, 'allow-usage-fixture'), 'local-only')
    await save(path.join(home, 'togle-profile.json'), { provider: 'codex', id: 'profile-1', name: 'Offline reports' })
    await save(path.join(home, 'auth.json'), {})
    await save(path.join(home, 'togle-account.json'), {
      kind: 'chatgpt', user: mode === 'changed' ? 'somebody-else' : 'fixture', workspace: 'test-workspace'
    })
    if (mode === 'blocked') await save(path.join(home, 'usage-blocked'), '')
    const due = Math.floor(Date.now() / 1000) - 1
    const revoked = mode === 'revoked'
    const schedule = {
      title: 'Check email', instructions: 'Review unresolved requests and upcoming deadlines.',
      service: 'email', profile: revoked ? 'paired:schedule' : 'profile-1', folder,
      first_day: new Date(due * 1000).toISOString().slice(0, 10), time: '09:00', repeat: 'weekdays', timezone: 'UTC'
    }
    await save(path.join(root, 'workspace.json'), {
      format: 1, next_task: 0, tasks: [], next_job: 1,
      jobs: [{ id: 1, version: 1, schedule, enabled: true, next_at: due, latest: null }],
      phone_jobs: revoked ? { 1: { device: 'no-such-device', binding: 'a'.repeat(64), profile: 'profile-1' } } : {}
    })
    const allowed = mode === 'allowed'
    await run(root, async wait => {
      await wait(async () => {
        const job = (await state()).jobs[0]
        return revoked ? !job.enabled : job.latest && !['starting', 'working'].includes(job.latest.state)
      })
    })
    const first = await state()
    const job = first.jobs[0]
    if (revoked) {
      assert(!job.enabled && !job.latest)
    } else {
      assert.equal(job.latest.state, allowed ? 'finished' : 'skipped', job.latest.notice)
      assert.equal(job.latest.at, due)
      assert(!job.latest.session && job.next_at > due)
      if (allowed) assert.equal(first.reports[1].rows.items[0].title, 'Grouped service update')
      else assert.match(job.latest.notice, /allowance/)
    }
    await run(root, () => delay(1500))
    const again = await state()
    assert.deepEqual(again.jobs, first.jobs)
    assert.deepEqual(again.reports, first.reports)
    assert.deepEqual(await lines(path.join(home, 'usage-reads.txt')), allowed ? ['true'] : mode === 'blocked' ? ['false'] : [])
    assert.deepEqual((await lines(path.join(root, 'service-checks.jsonl'))).map(row => JSON.parse(row).service), allowed ? ['email'] : [])
    assert.deepEqual(await lines(path.join(root, 'workspace-requests.jsonl')), [])
    console.log('Idle scheduled check and restart passed for ' + mode)
  } finally {
    const current = await lstat(root, { bigint: true })
    assert(current.isDirectory() && current.dev === identity.dev && current.ino === identity.ino)
    assert(path.dirname(root) === base && path.basename(root).startsWith(prefix) && await realpath(root) === root)
    await removeDeviceKeys(root)
    await rm(root, { recursive: true, maxRetries: 4 })
  }
}

for (const mode of ['allowed', 'blocked', 'changed', 'revoked']) await exercise(mode)
