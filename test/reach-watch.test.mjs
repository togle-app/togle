// A phone looks at an agent's screen: a real program in a real terminal on the computer, the relay between them, and the
// phone's own code at the other end. What the phone gets is drawn on a screen here, so the two can be compared.
import assert from 'node:assert/strict'
import { mkdtemp, rm, rmdir } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { inflateRawSync } from 'node:zlib'
import headless from '@xterm/headless'
import { cloudflareWorld, observeNotes, signedIn, until } from './host-harness.mjs'

const { RunnerHub, TaskBase, TerminalBackend } = await import('./.build/togle.mjs')
const agent = path.join(import.meta.dirname, 'fake-terminal-agent.mjs')

/** A computer with one task in a terminal, and a phone that may control it. */
async function world(t, { control = true, mode, onGrant, deliver, account = signedIn('token-watch') } = {}) {
  const folder = await mkdtemp(path.join(os.tmpdir(), 'togle-watch-'))
  const backend = new TerminalBackend({ runner: 'term-fake', name: 'Fake', command: `"${process.execPath}" "${agent}"` }, () => {})
  const hub = new RunnerHub({ backends: [backend], changed: () => computer?.tasksChanged() })
  const { relay, device, add } = await cloudflareWorld(t, { deliver, reconnect: true })
  const computer = await device('Studio PC', 'computer', {
    account,
    tasks: {
      list: async () => (await hub.list()).map(item => mode ? { ...item, screen: true, yolo: { ...mode } } : item),
      ...(mode && { setYolo(key, enabled, version, allowed) {
        assert.equal(key, task.key)
        assert.equal(version, mode.version)
        assert.equal(allowed(), true)
        if (enabled) onGrant?.(allowed)
        mode.enabled = enabled
        mode.version = 'after-' + version
        computer.tasksChanged()
      } }),
      answer() {}, replyChoice() {}, stop: key => hub.stop(key), endCommands: key => hub.endCommands(key),
      phone: {}, phoneMessage: async () => 'sent',
      terminal: (...args) => hub.acquireRemoteTerminal(...args),
      changePane: (...args) => hub.changeTerminalPane(...args),
      watchTerminal: (...args) => hub.watchTerminal(...args)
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

test('a phone watches the same real terminal at its own width while the desktop resizes', async t => {
  const { hub, computer, phone, folder, key, id } = await world(t)
  const view = page()
  const stop = phone.watchTerminal(id, key, { cols: 52, rows: 40 }, view)
  await until(() => view.text().includes('ready>'), 'the screen on the phone')
  assert.equal(view.screen.cols, 52)
  assert.deepEqual((await hub.watchTerminal(key, folder)).size(), { cols: 120, rows: 32 })
  const first = view.seen.resets

  hub.terminalWrite(key, 'typed on the computer\r')
  await until(() => view.text().includes('heard: typed on the computer'), 'live output')
  hub.terminalResize(key, 90, 25)
  assert.deepEqual((await hub.watchTerminal(key, folder)).size(), { cols: 90, rows: 25 })
  hub.terminalWrite(key, 'after the resize\r')
  // The agent writes its reply and the next prompt separately. Wait for
  // both before comparing the live phone view to the desktop snapshot.
  await until(() => view.text().endsWith('heard: after the resize\nready>'), 'output and prompt after the resize')
  const onComputer = page()
  onComputer.screen.resize(90, 25)
  await onComputer.draw({ data: (await (await hub.watchTerminal(key, folder)).snapshot()).text })
  assert.equal(view.text(), onComputer.text(), 'both screens show the same')

  // Watching holds nothing: a desktop can still take the keyboard, and it is the one that decides the size.
  const desktop = await hub.acquireRemoteTerminal(key, folder, { cols: 100, rows: 30 })
  assert.deepEqual((await hub.watchTerminal(key, folder)).size(), { cols: 100, rows: 30 })
  desktop.write('after desktop took over\r')
  await until(() => view.text().includes('heard: after desktop took over'), 'output from the desktop')
  assert.equal(view.screen.cols, 52)
  assert.equal(view.seen.resets, first, 'desktop resizes do not reset the phone')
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

test('an explicit phone terminal grant types in the right session, creates a same-folder shell and ends on revocation', async t => {
  const { hub, computer, phone, key, folder, phoneId, id, row } = await world(t)
  const change = (token, close) => phone.act(id, { what: 'change-pane', task: key, token, ...(close ? { close } : {}) })
  assert.equal(row().panes, undefined)
  await assert.rejects(change('a'.repeat(43)))
  await computer.setPhoneTerminal(id, phoneId, true, folder)
  await until(() => row()?.panes?.token, 'the terminal grant')
  const first = row().panes.token
  const view = page()
  let write
  const stop = phone.watchTerminal(id, key, { cols: 64, rows: 40 }, { ...view, input: key => { write = key } })
  await until(() => write && view.text().includes('ready>'), 'the phone keyboard')
  write('phone-')
  write('test-1\r')
  await until(() => view.text().includes('heard: phone-test-1'), 'typed text to arrive once')
  const stale = write
  stop()
  await change(first)
  await until(() => row()?.panes?.keys.length === 1, 'the shared extra pane')
  const { token, keys: [shell] } = row().panes
  assert.notEqual(first, token)
  await assert.rejects(change(first), /changed|again/)
  await assert.rejects(change(token, key))
  assert.deepEqual(hub.terminalPanes(key), [shell])
  const other = page()
  phone.watchTerminal(id, key, { cols: 64, rows: 40 }, { ...other, input: key => { write = key } }, shell)
  await until(() => !!write, 'the extra shell keyboard')
  write('pwd\r')
  await until(() => other.text().includes(path.basename(folder)), 'the agent folder in the project shell')
  assert.equal(other.screen.cols, 64, 'a same-folder shell also fits the phone')
  stale('stale-tab\r')
  assert.ok(!hub.terminalRead(key).text.includes('stale-tab'))
  await change(token, shell)
  await until(() => row()?.panes?.keys.length === 0 && !write, 'the extra pane to close')
  assert.throws(() => hub.terminalRead(shell))
  const again = page()
  phone.watchTerminal(id, key, { cols: 64, rows: 40 }, { ...again, input: key => { write = key } })
  await until(() => write && again.text().includes('ready>'), 'the original terminal')
  const staleWriter = write
  await computer.setPhoneTerminal(id, phoneId, false)
  await until(() => row()?.remoteTerminal && !row().panes && !write, 'the terminal to become read-only')
  staleWriter('revoked\r')
  await assert.rejects(change(first))
  assert.equal(hub.terminalRead(key).text.includes('revoked'), false)
  assert.deepEqual(hub.terminalPanes(key), [])
})

test('the phone must have an explicit grant and a current setting to change YOLO', async t => {
  const mode = { enabled: false, version: 'start' }
  let grant
  const { computer, phone, key, folder, phoneId, id, row } = await world(t, {mode,onGrant:allowed=>{grant=allowed}})
  const change = (enabled, token, lease) => phone.act(id, { what: 'set-yolo', task: key, enabled, token, ...(lease && { lease }) })
  assert.equal(row().yolo, undefined)
  await assert.rejects(change(true, 'x'.repeat(43)))
  await computer.setPhoneTerminal(id, phoneId, true, folder)
  await until(() => row()?.yolo?.token, 'the YOLO grant')
  const first = row().yolo.token
  await assert.rejects(change(true, first, '1'.repeat(24)))
  assert.equal(mode.enabled, false)
  await change(true, first)
  await until(() => row()?.yolo?.enabled && row().yolo.token !== first, 'the new mode')
  const second = row().yolo.token
  await assert.rejects(change(false, first))
  assert.equal(mode.enabled, true)
  await change(false, second)
  await until(() => !row()?.yolo?.enabled && row()?.yolo?.token, 'YOLO off')
  const old = row().yolo.token
  assert.equal(grant(),true)
  await computer.setPhoneTerminal(id, phoneId, false)
  assert.equal(grant(),false,'revocation invalidates the guard before the phone sees the next summary')
  await until(() => !row()?.yolo, 'phone grant withdrawal')
  await assert.rejects(change(true, old))
  assert.equal(mode.enabled, false)
  assert.equal(row().remoteTerminal, true)
})

test('a remote YOLO authorization stops applying when its project folder disappears', async t => {
  let grant
  const mode = {enabled:false,version:'start'}
  const {computer,phone,hub,key,folder,phoneId,id,row} = await world(t,{mode,onGrant:allowed=>{grant=allowed}})
  await computer.setPhoneTerminal(id,phoneId,true,folder)
  const token = await until(()=>row()?.yolo?.token,'folder-scoped YOLO grant')
  await phone.act(id,{what:'set-yolo',task:key,enabled:true,token})
  // Release the test PTY's working directory on Windows. The stand-in for
  // the agent keeps the original guard so its scope can be checked directly.
  await hub.stop(key)
  assert.equal(grant(),true)
  await until(async () => {
    try { await rmdir(folder); return true }
    catch (error) { if (error.code !== 'EBUSY') throw error; return false }
  }, 'the test PTY to release its working directory')
  assert.equal(grant(),false)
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
  const host = computer.terminalWatchers.of(phoneId)
  assert.equal(host?.controller, phoneId)
  await computer.setControlAccess(phoneId, false)
  assert.equal(host.controller, undefined, 'the host must revoke the lease before returning')
  // Lease closure and the replacement task list travel in separate messages.
  // Neither arrival order is a promise about the other.
  await until(() => view.seen.ended, 'the end of the look')
  await until(() => row() && row().remoteTerminal === undefined, 'the terminal offer to disappear from the phone')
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

test('each Codex client can scroll and edit its own prompt with a current grant while a shared PTY stays exclusive', async t => {
  const agent = new ScreenAgent('codex')
  const hub = new RunnerHub({ backends: [agent], changed() {} })
  t.after(() => hub.dispose())
  const folder = os.tmpdir()
  const { key } = await hub.start({ runner: 'codex', folder, prompt: 'Go' })
  const { task } = agent
  const desktopKeys = [], phoneKeys = []
  let grant = true
  const desktop = await hub.acquireRemoteTerminal(key, folder, { cols: 150, rows: 50 })
  task.terminal.write = text => desktopKeys.push(text)
  const size = { cols: 52, rows: 28 }
  const shared = await hub.watchTerminal(key, folder, size, undefined, () => grant)
  assert.throws(() => shared.write('shared'), /open on a desktop/)
  shared.close()
  let closed = 0
  task.screen.phoneScreen = async (check, room) => {
    check()
    return { program: 9, size: () => room, read: () => ({ text: '', end: 0 }),
      write: text => phoneKeys.push(text), close: async () => { closed++ } }
  }
  const phone = await hub.watchTerminal(key, folder, size, undefined, () => grant)
  assert.deepEqual(phone.size(), size)
  const wheel = '\x1b[<64;1;12M'
  phone.write(wheel)
  phone.write('my draft')
  desktop.write('desktop draft')
  assert.deepEqual(desktopKeys, ['desktop draft'])
  assert.deepEqual(phoneKeys, [wheel, 'my draft'])
  grant = false
  assert.throws(() => phone.write(wheel), /only be watched/)
  phone.close()
  phone.close()
  assert.equal(closed, 1)
  assert.equal(desktop.active(), true)
  desktop.close()
})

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
