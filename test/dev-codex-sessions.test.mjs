import assert from 'node:assert/strict'
import { test } from 'node:test'
import { devCodexSessions } from './.build/togle.mjs'

const thread = '01a1d400-0000-7000-8000-000000000001'
function session(runner, fields = {}) {
  return {
    runner, id: thread, key: runner + ':' + thread, origin: '1'.repeat(32),
    mine: true, screen: true, terminal: true, job: thread, state: 'working', pending: [], ...fields
  }
}
const personal = session('codex')
const company = session('codex-p-' + 'b'.repeat(20))
const saved = task => ({ ...task, state: 'idle', mine: false, screen: false, terminal: false, job: undefined })
function setup() {
  let value
  const calls = []
  const storage = { getItem: () => value, setItem: (_, text) => { value = text } }
  const launch = () => devCodexSessions(storage, async key => { calls.push(key) })
  return { calls, storage, launch, kept: () => JSON.parse(value) }
}

test('Dev restores only attached Codex terminals across launches, once per profile, without replaying input', () => {
  const { launch, calls, kept } = setup()
  const first = launch()
  first([personal, { ...company, held: ['Do not resend'], yolo: { enabled: true } }, session('claude')])
  assert.deepEqual(kept(), [personal.key, company.key].sort())
  const second = launch()
  second([])
  second([saved(personal), { ...saved(company), accountChanged: true }])
  assert.deepEqual(calls, [personal.key])
  second([saved(personal), saved(company)])
  second([saved(personal), saved(company)])
  assert.deepEqual(calls, [personal.key, company.key])
  second([personal, company])
  second([saved(personal), company])
  // A deliberate close is not undone on a refresh or on the next launch.
  launch()([saved(personal), saved(company)])
  assert.deepEqual(calls, [personal.key, company.key, company.key])
})

test('Dev leaves other owners, signed-out sessions, approvals and account changes alone', () => {
  for (const condition of [
    { signedOut: true }, { accountChanged: true }, { origin: undefined }, { pid: 123 }, { job: thread },
    { setup: 'login' }, { background: true }, { schedule: 'daily' }, { state: 'working' }, { state: 'waiting' },
    { pending: [{ id: 'approval' }] }, { commandsRunning: true }, { sessionId: 'other' }, { runner: company.runner }
  ]) {
    const { launch, calls } = setup()
    launch()([personal])
    launch()([{ ...saved(personal), ...condition }])
    assert.deepEqual(calls, [], JSON.stringify(condition))
  }
})

test('Dev does not reopen a session twice when the window reloads, opening fails, or a terminal is handed back', async () => {
  const { launch, calls, storage, kept } = setup()
  launch()([personal, company])
  const refresh = launch()
  refresh([personal, { ...company, terminal: false }])
  assert.deepEqual(calls, [])
  assert.deepEqual(kept(), [personal.key])
  const failed = devCodexSessions(storage, async key => { calls.push(key); throw Error('busy') })
  failed([saved(personal)])
  failed([saved(personal)])
  launch()([saved(personal)])
  assert.deepEqual(calls, [personal.key])
  storage.setItem('', 'bad JSON')
  launch()([saved(personal)])
  assert.deepEqual(kept(), [])
})
