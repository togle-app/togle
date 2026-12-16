// A phone looks at an agent's screen: a real program in a real terminal on the computer, the relay between them, and the
// phone's own code at the other end. What the phone gets is drawn on a screen here, so the two can be compared.
import assert from 'node:assert/strict'
import { mkdtemp, rm } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { inflateRawSync } from 'node:zlib'
import headless from '@xterm/headless'
import { cloudflareWorld, observeNotes, signedIn, until } from './host-harness.mjs'

const { RunnerHub, TaskBase, TerminalBackend } = await import('./.build/togle.mjs')
const agent = path.join(import.meta.dirname, 'fake-terminal-agent.mjs')

/** A computer with one task in a terminal, and a phone that may control it. */
async function world(t, { control = true, deliver, account = signedIn('token-watch') } = {}) {
  const folder = await mkdtemp(path.join(os.tmpdir(), 'togle-watch-'))
  const backend = new TerminalBackend({ runner: 'term-fake', name: 'Fake', command: `"${process.execPath}" "${agent}"` }, () => {})
  const hub = new RunnerHub({ backends: [backend], changed: () => computer?.tasksChanged() })
  const { relay, device, add } = await cloudflareWorld(t, { deliver, reconnect: true })
  const computer = await device('Studio PC', 'computer', {
    account,
    tasks: {
      list: () => hub.list(), answer() {}, replyChoice() {}, stop: key => hub.stop(key), endCommands: key => hub.endCommands(key),
      phone: {}, phoneMessage: async () => 'sent',
      watchTerminal: (key, where, size) => hub.watchTerminal(key, where, size)
    }
  })
  const phone = await device('Phone', 'phone')
  t.after(async () => {
    await hub.dispose()
    await rm(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
  })
  await computer.connectAccount()
  await until(() => computer.state().standing === 'member', 'the group')
  await add(computer, phone, control)
  await computer.setActOnThis(true)
  const task = await hub.start({ runner: 'term-fake', folder, prompt: 'Show the phone' })
  computer.tasksChanged()
  const id = computer.state().me.device
  const row = () => phone.remoteTasks().find(entry => entry.device === id)?.tasks.find(item => item.key === task.key)
  await until(() => row() && (!control || row().remoteTerminal), 'the task on the phone')
  return { relay, hub, computer, phone, folder, key: task.key, id, row, phoneId: phone.state().me.device }
}

/** A page of the phone: it draws what it is given on a screen of its own. */
function page() {
  const screen = new headless.Terminal({ cols: 10, rows: 5, allowProposedApi: true })
  const seen = { sizes: [], resets: 0, waits: 0, ended: undefined }
  const text = () => Array.from({ length: screen.rows }, (_, row) => screen.buffer.active.getLine(row)?.translateToString(true) ?? '').join('\n').trimEnd()
  return {
    seen, text, screen,
    async draw({ data, compressed, reset, size }) {
      if (reset) { seen.resets++; screen.reset() }
      if (size) { seen.sizes.push(`${size.cols}x${size.rows}`); screen.resize(size.cols, size.rows) }
      const words = compressed ? inflateRawSync(Buffer.from(data, 'base64')).toString('utf8') : data
      await new Promise(resolve => screen.write(words, resolve))
    },
    waiting() { seen.waits++ },
    ended(message) { seen.ended = message }
  }
}

test('a phone with control watches a real terminal as it is on the computer', async t => {
  const { hub, computer, phone, folder, key, id } = await world(t)
  const view = page()
  const stop = phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>'), 'the screen on the phone')
  assert.deepEqual(view.seen.sizes, ['120x32'], 'an open terminal keeps the size it has on the computer')

  hub.terminalWrite(key, 'typed on the computer\r')
  await until(() => view.text().includes('heard: typed on the computer'), 'live output')
  hub.terminalResize(key, 90, 25)
  await until(() => view.seen.sizes.at(-1) === '90x25', 'the new size')
  hub.terminalWrite(key, 'after the resize\r')
  await until(() => view.text().includes('heard: after the resize'), 'output after the resize')
  const onComputer = page()
  onComputer.screen.resize(90, 25)
  await onComputer.draw({ data: (await (await hub.watchTerminal(key, folder)).snapshot()).text })
  assert.equal(view.text(), onComputer.text(), 'both screens show the same')

  // Watching holds nothing: a desktop can still take the keyboard, and it is the one that decides the size.
  const desktop = await hub.acquireRemoteTerminal(key, folder, { cols: 100, rows: 30 })
  await until(() => view.seen.sizes.at(-1) === '100x30', 'the size of the desktop')
  desktop.close()
  assert.equal(computer.state().acted.filter(item => item.what === 'Watched a terminal').length, 1)
  assert.equal(view.seen.ended, undefined)

  stop()
  await new Promise(resolve => setTimeout(resolve, 150))
  const { resets } = view.seen, before = view.text()
  hub.terminalWrite(key, 'nobody looks\r')
  await new Promise(resolve => setTimeout(resolve, 300))
  assert.equal(view.text(), before, 'nothing comes after the page closed')
  assert.equal(view.seen.resets, resets)
})

test('a phone cannot type, resize or open anything through its look at a terminal', async t => {
  const noteOf = observeNotes(t)
  const answers = new Map()
  let lease
  const { hub, phone, key, id } = await world(t, { deliver: (box, forward, reply) => {
    const note = noteOf(box)
    if (note?.kind === 'terminal-response') { answers.set(note.id, note); lease ??= note.frame?.lease }
    forward()
    reply()
  } })
  const view = page()
  phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>') && lease, 'the screen on the phone')
  const before = hub.terminalRead(key).end
  const requests = [
    { op: 'sync', lease, sequence: 1, from: 0, input: 'typed by the phone\r' },
    { op: 'sync', lease, sequence: 1, from: 0, size: { cols: 40, rows: 10 } },
    { op: 'sync', lease, sequence: 1, from: 0, watch: true },
    { op: 'read', lease, from: 0 },
    { op: 'open', review: 'a'.repeat(43) }
  ]
  for (const [index, request] of requests.entries()) {
    const ask = String(index).padStart(22, 'q')
    await phone.send(id, { kind: 'terminal-request', id: ask, at: Date.now(), request })
    const answer = await until(() => answers.get(ask), `an answer to ${request.op}`)
    assert.equal(answer.frame, undefined)
    assert.equal(answer.error, 'A phone can only look at a terminal.')
  }
  assert.equal(hub.terminalRead(key).end, before, 'the program got no key')
  assert.deepEqual((await hub.watchTerminal(key, (await hub.list()).find(task => task.key === key).folder)).size(), { cols: 120, rows: 32 })
  await assert.rejects(async () => (await hub.watchTerminal(key, (await hub.list())[0].folder)).write('x'), /only be watched/)
})

test('only a phone with control may look, and taking control away ends it at once', async t => {
  const { computer, phone, key, id, row, phoneId } = await world(t, { control: false })
  assert.equal(row().remoteTerminal, undefined)
  const refused = page()
  phone.watchTerminal(id, key, { cols: 52, rows: 40 }, refused)
  assert.equal(refused.seen.ended, 'This terminal is closed.')

  await computer.setChatAccess(phoneId, true)
  await computer.setControlAccess(phoneId, true)
  await until(() => row()?.remoteTerminal === true, 'the terminal to be offered')
  const view = page()
  phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>'), 'the screen on the phone')
  await computer.setControlAccess(phoneId, false)
  await until(() => view.seen.ended, 'the end of the look')
  assert.equal(row()?.remoteTerminal, undefined)
})

test('signing out on the computer ends a look there at once', async t => {
  let user = 'ana'
  const account = { ...signedIn('token-watch'), who: () => user && { email: 'ana@example.com', user }, signOut: async () => { user = undefined } }
  const { computer, phone, key, id, phoneId } = await world(t, { account })
  const view = page()
  phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>'), 'the screen on the phone')
  // What the computer holds for the phone's look. Nothing else shows it: the connection stops with the sign-out.
  assert.ok(computer.terminalWatchers.of(phoneId))
  await computer.signOut()
  assert.equal(computer.terminalWatchers.of(phoneId), undefined)
  await until(() => view.seen.waits > 0, 'the phone to hear that the computer is gone')
})

test('a look survives a lost part, a lost connection and a second task', async t => {
  const noteOf = observeNotes(t)
  let lose = 0
  const { relay, hub, phone, phoneId, key, id, folder } = await world(t, { deliver: (box, forward, reply) => {
    if (noteOf(box)?.kind === 'terminal-output' && lose > 0) { lose--; reply(); return }
    forward()
    reply()
  } })
  const view = page()
  phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>'), 'the screen on the phone')
  lose = 2
  hub.terminalWrite(key, 'lost on the way\r')
  await until(() => view.text().includes('heard: lost on the way'), 'the lost part to come again')
  assert.equal(view.seen.waits, 0, 'without a new connection')

  for (const [device, what] of [[phoneId, 'the phone'], [id, 'the computer']]) {
    const { waits } = view.seen
    relay.members.get(device).terminate()
    await until(() => view.seen.waits > waits, `the page to hear that ${what} is gone`)
    assert.ok(view.text().includes('heard: lost on the way'), 'what was drawn stays')
    hub.terminalWrite(key, `${what} was away\r`)
    await until(() => view.text().includes(`heard: ${what} was away`), `the screen once ${what} is back`)
  }
  assert.equal(view.seen.ended, undefined)

  const other = await hub.start({ runner: 'term-fake', folder, prompt: 'Another one' })
  await until(() => phone.remoteTasks().find(entry => entry.device === id)?.tasks.some(item => item.key === other.key && item.remoteTerminal), 'the other task')
  const second = page()
  phone.watchTerminal(id, other.key, { cols: 52, rows: 40 }, second)
  await until(() => second.text().includes('ready>'), 'the other screen')
  hub.terminalWrite(other.key, 'in the other one\r')
  await until(() => second.text().includes('heard: in the other one'), 'output of the other one')
  assert.equal(view.text().includes('in the other one'), false)
})

/** An agent whose task goes on without its screen, as Claude Code's does. `free` is what it says of opening the screen to look. */
class ScreenAgent {
  constructor(runner) {
    this.runner = runner
    this.screens = true
  }
  async detect() { return { installed: true } }
  async list() { return [] }
  async close() {}
  async start({ folder }) {
    const task = this.task = new TaskBase()
    Object.assign(task, { runner: this.runner, id: 'one', title: 'One', folder, opened: [], send: async () => {}, stop: async () => {},
      endCommands: async () => 0, close: async () => {} })
    task.screen = { job: 'abc12345', pid: 1, open: false, line: '', session: () => 'one', hide: async () => {},
      show: async (_check, size) => {
        task.opened.push(size)
        task.terminal = { read: () => ({ text: 'drawn', end: 5 }), write() {}, resize() {}, size: () => size }
      } }
    task.setBase('working')
    return task
  }
}

test('a look opens a closed screen only when that takes it from nobody', async t => {
  const agent = new ScreenAgent('claude')
  const hub = new RunnerHub({ backends: [agent], changed() {} })
  t.after(() => hub.dispose())
  const folder = os.tmpdir()
  const { key } = await hub.start({ runner: 'claude', folder, prompt: 'Go' })
  const { task } = agent, size = { cols: 52, rows: 40 }
  const look = () => hub.watchTerminal(key, folder, size)

  await assert.rejects(look, /closed on the computer/, 'an agent that is its own screen would start again')
  task.screen.free = async () => false
  await assert.rejects(look, /closed on the computer/, 'the person has it open in a terminal of their own')
  assert.deepEqual(task.opened, [])
  await assert.rejects(hub.watchTerminal(key, path.join(folder, 'other'), size), /closed on the computer/)

  task.screen.free = async () => true
  const terminal = await look()
  assert.deepEqual(task.opened, [size], 'nobody looks at it there, so it takes the width of the phone')
  assert.equal(terminal.read().text, 'drawn')
  assert.equal(terminal.active(), true)
  assert.throws(() => terminal.write('x'), /only be watched/)
  assert.throws(() => terminal.resize(10, 10), /only be watched/)
  await look()
  assert.equal(task.opened.length, 1, 'an open screen is not opened again')
  task.terminal = undefined
  assert.equal(terminal.active(), false, 'the look ends with the screen')
})
