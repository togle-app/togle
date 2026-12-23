import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { after, test } from 'node:test'
import headless from '@xterm/headless'
const T = await import('./.build/togle.mjs')

// An agent without ACP, run in a real pseudo-terminal (node-pty) by the hub: the stand-in in fake-terminal-agent.mjs.

const made = []
const scratch = () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'togle-terminal-'))
  made.push(dir)
  return dir
}
after(() => {
  for (const dir of made) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
})
const agent = path.join(import.meta.dirname, 'fake-terminal-agent.mjs')
const command = (rest = '') => `"${process.execPath}" "${agent}"${rest ? ` ${rest}` : ''}`
const until = async (check, what, ms = 15_000) => {
  const began = Date.now()
  while (Date.now() - began < ms) {
    if (await check()) return
    await new Promise((resolve) => setTimeout(resolve, 25))
  }
  assert.fail(`timed out waiting for ${what}`)
}
const plain = (text) => text.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07]*\x07/g, '')

const hubWith = (rest) => {
  const told = []
  const backend = new T.TerminalBackend({ runner: 'term-fake', name: 'Fake', command: command(rest) }, (chunk) => told.push(chunk))
  const hub = new T.RunnerHub({ backends: [backend], changed() {} })
  return { hub, told, backend }
}
const seen = async (hub, key) => (await hub.list()).find((task) => task.key === key)

test('splitting and resizing preserves the main terminal and untouched columns', () => {
  const main = { key: 'main', primary: true, title: 'Agent' }
  const start = { root: main, expanded: false, active: main.key }
  assert.equal(T.removePane(start, 'main'), start)
  let layout = T.addPane(start, 'main', 'x', 'tests', 'Tests')
  layout = T.addPane(layout, 'tests', 'y', 'logs', 'Logs')
  assert.equal(layout.active, 'logs')
  const { panes, dividers } = T.paneGeometry(layout.root)
  assert.deepEqual(panes.map(p => p.box), [
    { x: 0, y: 0, w: .5, h: 1 }, { x: .5, y: 0, w: .5, h: .5 }, { x: .5, y: .5, w: .5, h: .5 }
  ])
  assert.equal(panes[0].pane, main)
  assert.equal(T.removePane(layout, 'main'), layout)
  assert.equal(T.addPane(layout, 'logs', 'x', 'main', 'Copy'), layout)
  const resized = T.resizeSplit(layout.root, dividers[1].split, 1)
  assert.equal(resized.second.ratio, .85)
  assert.equal(resized.ratio, .5)
  const closed = T.removePane({ ...layout, root: resized, expanded: true }, 'tests')
  assert.equal(closed.root.second.slot, 2)
  const back = T.removePane(closed, 'logs')
  assert.deepEqual(back, start)
})

test('extra panes use independent local shells in the agent folder and cannot close its terminal', async t => {
  const { hub } = hubWith('--message={task}')
  t.after(() => hub.dispose())
  const folder = scratch()
  const view = await hub.start({ runner: 'term-fake', folder, prompt: 'Primary' })
  const other = await hub.start({ runner: 'term-fake', folder, prompt: 'Other' })
  await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the main terminal')
  const chunks = []
  const pane = await hub.openTerminalPane(view.key, chunk => chunks.push(chunk))
  assert.deepEqual(hub.terminalPanes(view.key), [pane])
  assert.deepEqual(hub.terminalPanes(other.key), [])
  await assert.rejects(hub.closeTerminalPane(other.key, pane))
  await assert.rejects(hub.closeTerminalPane(view.key, view.key))
  assert.equal((await hub.list()).length, 2)
  await assert.rejects(hub.acquireRemoteTerminal(pane, folder))
  assert.deepEqual(hub.terminalSummary(pane, 0), { available: false })
  const output = () => plain(hub.terminalRead(pane).text)
  await until(() => chunks.length, 'the shell to start')
  hub.terminalWrite(pane, 'pwd\r')
  await until(() => output().includes(path.basename(folder)), 'the agent folder')
  assert.ok(chunks.every(chunk => chunk.key === pane))
  hub.terminalWrite(view.key, 'still running\r')
  await until(() => plain(hub.terminalRead(view.key).text).includes('heard: still running'), 'the agent alone to receive its input')
  assert.equal(output().includes('still running'), false)
  hub.terminalWrite(pane, 'exit\r')
  await until(() => !hub.terminalPanes(view.key).includes(pane), 'exit to close the split automatically')
  assert.deepEqual((await hub.detail(view.key)).task.paneKeys ?? [], [], 'the split also leaves the session layout')
  assert.throws(() => hub.terminalRead(pane))
  assert.equal((await seen(hub, view.key)).state, 'working')
  const second = await hub.openTerminalPane(view.key, () => {})
  await hub.close(view.key)
  assert.throws(() => hub.terminalRead(second))
})

test('all remote panes belong to one controlling desktop and independently lose their grants', async t => {
  const group = new T.DesktopTerminals()
  t.after(() => group.close())
  const sent = [], closed = []
  const acquire = (id, allowed = () => true) => async () => ({
    allowed, terminal: {
      active: () => true, read: () => ({ text: id, end: id.length }),
      write(text) { sent.push([id,text]) }, resize() {}, close() { closed.push(id) }
    }
  })
  let allowed = true
  const one = await group.openFor('desktop').open('desktop', acquire('agent'))
  const two = await group.openFor('desktop', 1).open('desktop', acquire('tests', () => allowed))
  assert.throws(() => group.openFor('another', 2), /already using/)
  const send = (frame, input) => group.forLease(frame.lease).sync('desktop', {
    op: 'sync', lease: frame.lease, sequence: 1, from: frame.end, input
  })
  await send(two, 'two')
  await send(one, 'one')
  assert.deepEqual(sent, [['tests','two'], ['agent','one']])
  allowed = false
  group.check()
  assert.deepEqual(closed, ['tests'])
  assert.equal(group.forLease(one.lease).controller, 'desktop')
  for (const pane of [-1, 0, 1.5, '2', 6, 100, null]) assert.equal(T.terminalRequest({ op:'open', task:'agent', pane }), false)
  assert.equal(T.terminalRequest({ op:'open', task:'agent', pane: 2 }), true)
  assert.equal(T.terminalRequest({ op:'open', review:'f'.repeat(24), pane: 1 }), false)
})

async function watchTerminal(t, send, outputReceipts = false) {
  const host = new T.TerminalHost()
  t.after(() => host.close())
  let printed = '', changed
  const { lease } = await host.open('desktop', async () => ({
    allowed: () => true,
    terminal: {
      active: () => true,
      read: () => ({ text: printed, end: printed.length }),
      onOutput: listener => { changed = listener; return () => { changed = undefined } },
      write() {}, resize() {}, close() {}
    }
  }), undefined, undefined, outputReceipts)
  host.watch('desktop', lease, 0, send)
  return { host, lease, print: text => { printed += text; changed?.() } }
}

test('busy remote terminal output is paced as the relay acknowledges it', async t => {
  const firstAck = Promise.withResolvers()
  t.after(() => firstAck.resolve())
  const sent = []
  const { print } = await watchTerminal(t, async frame => {
    sent.push({ frame, at: performance.now() })
    if (sent.length === 1) await firstAck.promise
  })
  const first = 'Build started\n'
  const burst = 'Compiled a build module\n'.repeat(2000)
  print(first)
  assert.equal(sent.length, 1, 'the first output starts immediately')
  print(burst)
  assert.equal(sent.length, 1, 'the relay acknowledgement remains in flight')
  firstAck.resolve()
  await until(() => sent.at(-1).frame.next === first.length + burst.length, 'all output to arrive', 3000)
  assert.ok(sent.length > 3)
  assert.ok(sent.every(({ at }, index) => index === 0 || at - sent[index - 1].at >= 50), 'the host spaces out successive frames')
  assert.ok(sent.map(({ frame }) => frame.data).join('') === first + burst, 'all the output arrives in order')
})

test('remote terminal output waits for applied receipts while keys continue and a large backlog is collapsed', async t => {
  const host = new T.TerminalHost()
  const snapshotAccepted = Promise.withResolvers()
  t.after(() => { host.close(); snapshotAccepted.resolve() })
  const device = 'desktop'
  let text = '', changed
  const keys = [], sent = []
  const opened = await host.open(device, async () => ({
    allowed: () => true,
    terminal: {
      active: () => true, read: () => ({ text, end: text.length }),
      onOutput: listener => { changed = listener; return () => { changed = undefined } },
      write(input) { keys.push(input) }, resize() {}, close() {}
    }
  }), undefined, undefined, true)
  const { lease } = opened
  host.watch(device, lease, opened.next, async frame => {
    sent.push(frame)
    if (frame.reset) await snapshotAccepted.promise
  })
  const print = more => { text += more; changed() }
  const modes = '\x1b[?1049h\x1b[?2004h'
  print(modes + 'Build started\r\n')
  print('Loading modules\r\n')
  await until(() => sent.length === 2, 'two small output frames')

  const current = '\x1b[2J\x1b[HFinished\r\n'
  print('Compiling another module\r\n'.repeat(2400) + current)
  const input = await host.sync(device, { op: 'sync', lease, sequence: 1, from: 0, input: 's' })
  assert.deepEqual(keys, ['s'])
  assert.equal(input.data, '')
  await new Promise(resolve => setTimeout(resolve, 180))
  assert.equal(sent.length, 2, 'relay acceptance does not fill the slow viewer with more output')
  assert.equal(opened.outputReceipts, true)

  host.receipt('another desktop', lease, sent[1].next)
  host.receipt(device, lease, text.length)
  assert.equal(sent.length, 2, 'a different device and an unsent cursor cannot release the window')
  host.receipt(device, lease, sent[1].next)
  await until(() => sent.length === 3, 'a replacement for the backlog')
  const snapshot = sent[2]
  assert.equal(snapshot.reset, true)
  assert.equal(snapshot.data, modes + current)
  assert.equal(snapshot.next, text.length)

  host.receipt(device, lease, snapshot.next)
  print('New output\r\n')
  await until(() => sent.length === 4, 'live output while the snapshot relay reply is held')
  assert.equal(sent[3].data, 'New output\r\n')
})

test('a terminal keep waits for queued writes and recovers missing output from the applied cursor', async t => {
  const sent = []
  const { host, lease, print } = await watchTerminal(t, async frame => { sent.push(frame) }, true)
  print('First\r\n')
  print('Second\r\n')
  await until(() => sent.length === 2, 'two output frames')
  await new Promise(resolve => setTimeout(resolve, 1050))

  host.keep('desktop', lease, 0, true)
  assert.equal(sent.length, 2, 'a keep cannot resend output while the renderer holds it')
  host.keep('desktop', lease, 0)
  await until(() => sent.length === 3, 'the missing output to be retried')
  assert.equal(sent[2].data, 'First\r\nSecond\r\n')

  host.keep('desktop', lease, sent[2].next)
  print('Third\r\n')
  await until(() => sent.length === 4, 'the keep to acknowledge the applied output')
  host.keep('desktop', lease, 0)
  assert.equal(sent.length, 4, 'a late keep cannot rewind the confirmed position')
  assert.equal(sent[3].data, 'Third\r\n')
})

// A phone that only looks. It has drawn each part as soon as it arrives, unless `send` says otherwise.
async function lookAt(t, { screen, send = async () => {} } = {}) {
  const host = new T.TerminalHost()
  t.after(() => host.close())
  const sent = [], size = { cols: 120, rows: 32 }
  let printed = 'what led to this screen', changed, lease
  const terminal = {
    watching: true,
    active: () => true,
    read: () => ({ text: printed, end: printed.length }),
    size: () => ({ ...size }),
    snapshot: async () => screen === undefined ? { text: `screen ${size.cols}`, end: printed.length, size: { ...size } } : screen(printed, size),
    onOutput: listener => { changed = listener; return () => { changed = undefined } },
    write() {}, resize() {}, close() {}
  }
  const first = await host.open('phone', async () => ({ allowed: () => true, terminal }), undefined, undefined, true, true)
  lease = first.lease
  host.watch('phone', lease, first.next, async frame => {
    sent.push(frame)
    await send(frame, sent.length)
    host.receipt('phone', lease, frame.next)
  })
  return { host, lease, first, sent, print: text => { printed += text; changed?.() },
    resize: (cols, rows) => { Object.assign(size, { cols, rows }); changed?.() } }
}
const parts = frames => frames.map(({ data, reset, size }) => [data, ...(reset ? [size ?? 'no size'] : [])])
const settled = () => new Promise(resolve => setTimeout(resolve, 400))

test('whoever looks at a terminal gets the screen as it is with its size, what is printed, and a new screen at another size', async t => {
  const { first, sent, print, resize } = await lookAt(t)
  assert.deepEqual(parts([first]), [['screen 120', { cols: 120, rows: 32 }]])
  print('one ')
  await until(() => sent.length === 1, 'what was printed')
  resize(90, 25)
  await until(() => sent.length === 2, 'the screen at its new size')
  print('two')
  await until(() => sent.length === 3, 'what was printed after it')
  await settled()
  assert.deepEqual(parts(sent), [['one '], ['screen 90', { cols: 90, rows: 25 }], ['two']])
})

test('a new screen that gets lost on its way comes again, with its size', async t => {
  const { host, lease, first, sent, resize } = await lookAt(t, { send: async (_frame, count) => { if (count === 1) throw new Error('connection lost') } })
  resize(90, 25)
  await until(() => sent.length === 1, 'the screen at its new size')
  await settled()
  host.keep('phone', lease, first.next)
  await until(() => sent.length === 2, 'the same screen again')
  assert.deepEqual(parts(sent), Array(2).fill(['screen 90', { cols: 90, rows: 25 }]))
})

test('a screen that cannot be captured, or is too large to send whole, goes out once, with its size', async t => {
  // Text that does not get smaller, more than any frame holds.
  const noise = randomBytes(52_500).toString('base64')
  for (const screen of [() => undefined, (printed, size) => ({ text: noise, end: printed.length, size: { ...size } })]) {
    const { first, sent, print, resize } = await lookAt(t, { screen })
    assert.deepEqual(parts([first]), [['what led to this screen', { cols: 120, rows: 32 }]])
    print(' and on')
    await until(() => sent.length === 1, 'what was printed')
    resize(90, 25)
    await until(() => sent.length === 2, 'the screen at its new size')
    await settled()
    assert.deepEqual(parts(sent), [[' and on'], ['what led to this screen and on', { cols: 90, rows: 25 }]])
  }
})

test('rate-limited terminal output resumes on the same lease', async t => {
  const attempts = [], delivered = []
  const { lease, print } = await watchTerminal(t, async frame => {
    attempts.push({ frame, at: performance.now() })
    if (attempts.length === 2) throw new T.CourierError('too-many', 'Slow down and retry.', true)
    delivered.push(frame)
  })
  const first = 'Build started\n'
  const blocked = 'Compiled a build module\n'
  const more = 'Build finished\n'
  print(first)
  print(blocked)
  await until(() => attempts.length === 2, 'the relay to reject the second frame', 1500)
  print(more)
  await until(() => delivered.length === 2, 'the host to retry without a viewer keepalive', 3000)
  assert.equal(attempts.length, 3)
  assert.ok(attempts[2].at - attempts[1].at >= 950, 'the retry waits for the rate window to reset')
  assert.deepEqual(delivered.map(frame => frame.data), [first, blocked + more])
  assert.ok(delivered.every(frame => frame.lease === lease))
})

test('reopening a remote terminal jumps over a large backlog and follows live output', async t => {
  const host = new T.TerminalHost()
  t.after(() => host.close())
  const stream = 's'.repeat(22)
  const modes = '\x1b[?1049h\x1b[?2004h'
  let output = modes + 'Build started\r\n', changed, firstReader = true
  const open = cursor => host.open('desktop', async () => ({
    allowed: () => true,
    terminal: {
      active: () => true, stream, firstReader,
      read: () => ({ text: output, end: output.length }),
      onOutput: listener => { changed = listener; return () => { changed = undefined } },
      write() {}, resize() {}, close() {}
    }
  }), cursor)
  const first = await open()
  host.release('desktop', first.lease)
  firstReader = false
  output += 'Config loaded\r\n'
  const short = await open({ stream, from: first.next })
  assert.equal(short.reset, undefined)
  assert.equal(short.data, 'Config loaded\r\n')
  host.release('desktop', short.lease)

  const latest = '\x1b[2J\x1b[HBuild finished\r\nexit status 0\r\n'
  output += 'Compiling another module\r\n'.repeat(1800) + latest
  const caughtUp = await open({ stream, from: short.next })
  assert.equal(caughtUp.reset, true)
  assert.equal(caughtUp.data, modes + latest)
  assert.equal(caughtUp.next, output.length)

  const sent = []
  const ack = Promise.withResolvers()
  t.after(() => ack.resolve())
  host.watch('desktop', caughtUp.lease, caughtUp.next, async frame => {
    sent.push(frame.data)
    if (sent.length === 1) await ack.promise
  })
  output += 'New output\r\n'
  changed()
  await until(() => sent.length === 1, 'the first live frame')
  output += 'More output\r\n'
  changed()
  ack.resolve()
  await until(() => sent.length === 2, 'the second live frame')
  assert.deepEqual(sent, ['New output\r\n', 'More output\r\n'])
  host.release('desktop', caughtUp.lease)

  const plainTail = 'x'.repeat(11_989) + 'Finished\r\n'
  output += 'Old output\r\n'.repeat(2500) + '😀' + plainTail
  const withoutCursor = await open()
  assert.equal(withoutCursor.data, modes + plainTail)
  assert.equal(withoutCursor.next, withoutCursor.end)
})

test('a remote terminal restores rows that a busy agent has not redrawn', async t => {
  const host = new T.TerminalHost()
  t.after(() => host.close())
  const pty = {
    pid: 1, cols: 120, rows: 32, onData(listen) { this.print = listen },
    onExit(listen) { this.finish = listen }, write() {}, resize() {}, kill() {}
  }
  const task = new T.TerminalTask('term-fake', 'partial-screen', 'Partial screen', scratch(), 'Fake', pty, undefined, () => {}, () => {})
  t.after(() => pty.finish({ exitCode: 0 }))
  const open = cursor => host.open('desktop', async () => ({
    allowed: () => true,
    terminal: {
      active: () => true, stream: 't'.repeat(22), firstReader: !cursor,
      read: () => task.read(), snapshot: () => task.snapshot?.(),
      onOutput: listener => task.onOutput(listener), write() {}, resize() {}, close() {}
    }
  }), cursor)
  pty.print('\x1b[?1049h\x1b[?2004h\x1b[2J\x1b[HReview summary\r\nWork to keep on screen\x1b[31;1HReady')
  const first = await open()
  host.release('desktop', first.lease)
  pty.print('\x1b[31;1H\x1b[2KShell is still working'.repeat(18_000))
  pty.print('\x1b[31;1H\x1b[2KChecks complete\x1b[31;1H\x1b[38;5;')
  assert.ok(task.read().start > first.next, 'the terminal already discarded its original drawing commands')

  const restored = await open({ stream: first.stream, from: first.next })
  assert.equal(restored.reset, true)
  assert.equal(restored.next, task.read().end)
  assert.match(restored.data, /Review summary/)
  assert.match(restored.data, /Work to keep on screen/)
  assert.match(restored.data, /Checks complete/)
  assert.doesNotMatch(restored.data, /Shell is still working/)
  assert.match(restored.data, /\x1b\[\?2004h/)
  assert.ok(restored.data.length < 1000, 'reopening sends one current screen')

  const screen = new headless.Terminal({ cols: pty.cols, rows: pty.rows, allowProposedApi: true })
  t.after(() => screen.dispose())
  const draw = data => new Promise(resolve => screen.write(data, resolve))
  await draw(restored.data)
  assert.equal(screen.buffer.active.getLine(0).translateToString(true), 'Review summary')
  assert.equal(screen.buffer.active.getLine(1).translateToString(true), 'Work to keep on screen')
  assert.equal(screen.buffer.active.getLine(30).translateToString(true), 'Checks complete')

  pty.print('45m\x1b[2KNew output')
  const live = host.read('desktop', { op: 'read', lease: restored.lease, from: restored.next })
  assert.equal(live.data, '45m\x1b[2KNew output')
  await draw(live.data)
  assert.equal(screen.buffer.active.getLine(30).translateToString(true), 'New output')
  assert.equal(screen.buffer.active.getLine(30).getCell(0).getFgColor(), 45, 'a split escape sequence still applies to live output')
})

test('a failed terminal output delivery is retried on the same lease', async t => {
  const host = new T.TerminalHost()
  t.after(() => host.close())
  const device = 'desktop'
  const sent = []
  const { promise: firstDelivery, reject: failDelivery } = Promise.withResolvers()
  let printed = ''
  let onOutput
  let allowed = true
  let closed = 0
  const { lease } = await host.open(device, async () => ({
    allowed: () => allowed,
    terminal: {
      active: () => true,
      read: () => ({ text: printed, end: printed.length }),
      onOutput: listener => { onOutput = listener; return () => { onOutput = undefined } },
      write() {},
      resize() {},
      close() { closed++ }
    }
  }))
  host.watch(device, lease, 0, frame => {
    sent.push(frame)
    return sent.length === 1 ? firstDelivery : Promise.resolve()
  })
  printed = 'first output'
  onOutput()
  assert.equal(sent.length, 1)
  failDelivery(new Error('The relay did not acknowledge delivery.'))
  await firstDelivery.catch(() => undefined)

  printed += ' and more output'
  onOutput()
  assert.equal(sent.length, 1, 'the host waits for the viewer cursor before retrying')
  assert.doesNotThrow(() => host.keep(device, lease, 0))
  await until(() => sent.length === 2, 'the dropped output to be retried')
  assert.deepEqual(sent.map(frame => frame.data), ['first output', printed])
  assert.ok(sent.every(frame => frame.lease === lease))
  assert.equal(closed, 0)

  allowed = false
  host.check()
  assert.equal(closed, 1)
  assert.throws(() => host.keep(device, lease, 0), /access ended/)
})

test('a delayed terminal keep can refresh its lease and only its viewer can resume after expiry', async t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] })
  const host = new T.TerminalHost()
  t.after(() => host.close())
  const desktop = 'first desktop'
  const stream = 's'.repeat(22)
  let active = true
  let closes = 0
  const acquire = async () => ({
    allowed: () => true,
    terminal: {
      stream,
      active: () => active,
      read: () => ({ text: 'ready>', end: 6 }),
      onOutput: () => () => {},
      write() {},
      resize() {},
      close() { closes++ }
    }
  })
  const first = await host.open(desktop, acquire)
  host.watch(desktop, first.lease, first.next, async () => {})
  t.mock.timers.tick(10_000)
  assert.doesNotThrow(() => host.keep(desktop, first.lease, first.next))
  assert.equal(closes, 0)

  t.mock.timers.tick(30_000)
  assert.throws(() => host.keep(desktop, first.lease, first.next), /connection timed out/)
  const cursor = { stream, from: first.next }
  await assert.rejects(host.open('another desktop', acquire, cursor, first.lease), /Open it again/)
  const resumed = await host.open(desktop, acquire, cursor, first.lease)
  assert.notEqual(resumed.lease, first.lease)
  assert.equal(resumed.reset, undefined)
  assert.equal(resumed.data, '')
  await assert.rejects(host.open(desktop, acquire, cursor, first.lease), /Open it again/)

  active = false
  assert.throws(() => host.read(desktop, { op: 'read', lease: resumed.lease, from: resumed.next }), /access ended/)
  await assert.rejects(host.open(desktop, acquire, cursor, resumed.lease), /Open it again/)
})

test('an agent without ACP runs in a terminal of its own, with the task\'s words where {task} stands', async () => {
  const { hub, told } = hubWith('--message={task}')
  try {
    assert.deepEqual((await hub.status()).map((agent) => [agent.runner, agent.installed]), [['term-fake', true]])
    const view = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Fix the "flaky" test & the docs' })
    assert.match(view.key, /^term-fake:/)
    assert.deepEqual([view.terminal, view.words, view.state], [true, undefined, 'working'], 'its words were given: none wait')
    await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the agent to start')
    assert.ok(plain(hub.terminalRead(view.key).text).includes('started with ["--message=Fix the \\"flaky\\" test & the docs"]'), 'the words, as one argument, as typed')
    // What the person types reaches it, and what it prints comes back, to the window as well, in order.
    hub.terminalWrite(view.key, 'hello\r')
    await until(() => plain(hub.terminalRead(view.key).text).includes('heard: hello'), 'the answer')
    // What it printed goes to the window a moment later (in one piece): wait for the last part before comparing.
    const sentOf = () => told.filter((chunk) => chunk.key === view.key)
    await until(() => sentOf().length > 0 && sentOf().at(-1).at + sentOf().at(-1).data.length === hub.terminalRead(view.key).end, 'the last part to be sent to the window')
    const sent = sentOf()
    assert.ok(sent.length > 0)
    for (let n = 1; n < sent.length; n++) assert.equal(sent[n].at, sent[n - 1].at + sent[n - 1].data.length, 'each part starts where the last ended')
    const { text, end } = hub.terminalRead(view.key)
    assert.equal(end, sent.at(-1).at + sent.at(-1).data.length)
    assert.equal(text, sent.map((chunk) => chunk.data).join(''), 'what is read is all it printed')
    hub.terminalResize(view.key, 90, 20)
    // It ends by itself: done, or why not.
    hub.terminalWrite(view.key, 'exit 0\r')
    await until(async () => (await seen(hub, view.key))?.state === 'idle', 'it to be done')
    const second = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Another' })
    await until(() => plain(hub.terminalRead(second.key).text).includes('ready>'), 'the second to start')
    hub.terminalWrite(second.key, 'exit 3\r')
    await until(async () => (await seen(hub, second.key))?.state === 'failed', 'it to stop with an error')
    assert.equal((await seen(hub, second.key)).line, 'Fake stopped (exit code 3).')
  } finally {
    await hub.dispose()
  }
})

test('without {task} the words wait, and are typed in on the person\'s click, without Enter', async () => {
  const { hub } = hubWith()
  try {
    const view = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Rename the module\nand update the imports' })
    assert.equal(view.words, 'Rename the module\nand update the imports')
    await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the agent to start')
    assert.ok(plain(hub.terminalRead(view.key).text).includes('started with []'), 'nothing of the words in its command')
    hub.typeWords(view.key)
    await until(() => plain(hub.terminalRead(view.key).text).includes('Rename the module and update the imports'), 'the words typed, as one line')
    await new Promise((resolve) => setTimeout(resolve, 300))
    assert.ok(!plain(hub.terminalRead(view.key).text).includes('heard:'), 'and no Enter: the person presses it')
    assert.equal((await seen(hub, view.key)).words, undefined, 'typed in, they no longer wait')
    hub.terminalWrite(view.key, '\r')
    await until(() => plain(hub.terminalRead(view.key).text).includes('heard: Rename the module and update the imports'), 'Enter, from the person')
  } finally {
    await hub.dispose()
  }
})

test('the host keyboard reclaims a real terminal from a remote desktop without restarting its agent', async () => {
  const { hub } = hubWith()
  try {
    const folder = scratch()
    const task = await hub.start({ runner: 'term-fake', folder, prompt: 'Test remote keys' })
    const remote = await hub.acquireRemoteTerminal(task.key, folder)
    await until(() => plain(remote.read().text).includes('ready>'), 'the terminal to accept keys')
    await assert.rejects(hub.acquireRemoteTerminal(task.key, folder), /unavailable/)
    remote.resize(92, 26)
    remote.write('from remote\r')
    await until(() => plain(remote.read().text).includes('heard: from remote'), 'the remote reply')
    hub.terminalWrite(task.key, 'from host\r')
    assert.equal(remote.active(), false)
    assert.throws(() => remote.write('stale\r'), /ended on the host/)
    await until(() => plain(hub.terminalRead(task.key).text).includes('heard: from host'), 'the local reply')
    const next = await hub.acquireRemoteTerminal(task.key, folder)
    assert.ok(plain(next.read().text).includes('heard: from remote'))
    next.close()
  } finally {
    await hub.dispose()
  }
})

test('a reply to a screen nobody looks at waits for it to be drawn, is typed as one line with Enter, and is never a command of the agent’s own', async () => {
  const told = []
  const backend = new T.TerminalBackend({ runner: 'term-fake', name: 'Fake', command: command() }, (chunk) => told.push(chunk))
  try {
    const task = await backend.start({ folder: scratch(), prompt: 'Start' })
    // Before anything is drawn it waits (up to its limit); once the prompt is there and quiet, it is settled.
    const began = Date.now()
    await task.settled(300, 10_000)
    assert.ok(plain(task.read().text).includes('ready>'), 'settled once the program had drawn its prompt')
    assert.ok(Date.now() - began >= 250, 'and had been quiet for a while')
    await task.submit('two\nlines\twith a tab')
    await until(() => plain(task.read().text).includes('heard: two lines with a tab'), 'the reply to be heard as one line, with Enter')
    const files = ['C:\\test files\\togle-release.pub', '/tmp/notes.log']
    const message = T.withFilePaths('Review these', files)
    await task.submit(message)
    const recorded = () => /heard: (Review these[^\r\n]*)/.exec(plain(task.read().text))?.[1] ?? ''
    await until(() => T.splitPictures(recorded()).files.length === 2, 'both attachments in the terminal reply')
    assert.deepEqual(T.splitPictures(recorded()), { words: 'Review these', files })
    assert.equal(T.messageKey(recorded()), T.messageKey(message))
    // A quote and its reply, as Chat sends them (src/shared/quote.ts): typed as one line, heard whole, and read back by Chat.
    await task.submit(T.withQuote('Two plans\nit is.', 'Make it\ncheaper.'))
    await until(() => plain(task.read().text).includes('heard: Replying to “Two plans it is.”: Make it cheaper.'), 'the quote and its reply to be heard as one line')
    assert.deepEqual(T.splitQuote('Replying to “Two plans it is.”: Make it cheaper.'), { quote: 'Two plans it is.', reply: 'Make it cheaper.' })
    assert.throws(() => T.refuseCommand('/model'), /command is typed on the agent/)
    assert.throws(() => T.refuseCommand('  !ls'), /command is typed on the agent/)
    assert.doesNotThrow(() => T.refuseCommand('run the tests / and the linter'))
    await assert.rejects(() => task.submit('/clear'), /command is typed on the agent/)
    // A program that never draws anything does not hold the reply for ever.
    const quiet = await backend.start({ folder: scratch(), prompt: 'Quiet' })
    await quiet.close()
    await quiet.settled(300, 400)
  } finally {
    await backend.close()
  }
})

test('Stop is Ctrl+C, and End it ends the agent: either way the task is stopped, not an error', async () => {
  const { hub } = hubWith()
  try {
    const first = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Long work' })
    await until(() => plain(hub.terminalRead(first.key).text).includes('ready>'), 'the agent to start')
    await hub.stop(first.key)
    await until(async () => (await seen(hub, first.key))?.state === 'stopped', 'Ctrl+C to stop it')
    const second = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'More work' })
    await until(() => plain(hub.terminalRead(second.key).text).includes('ready>'), 'the second to start')
    assert.equal(await hub.endCommands(second.key), 1)
    await until(async () => (await seen(hub, second.key))?.state === 'stopped', 'End it to stop it')
    await assert.rejects(hub.open('term-fake:none'), /gone|terminal|not/i)
  } finally {
    await hub.dispose()
  }
})

test('the words are one argument whatever they hold, and lose what a terminal would take as keys', async () => {
  const { hub } = hubWith('{task}')
  const started = async (prompt) => {
    const view = await hub.start({ runner: 'term-fake', folder: scratch(), prompt })
    await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the agent to start')
    const line = plain(hub.terminalRead(view.key).text).split(/\r?\n/).find((text) => text.startsWith('started with'))
    await hub.endCommands(view.key)
    return JSON.parse(line.slice('started with '.length))
  }
  try {
    assert.deepEqual(await started('"Fix the bug" --yolo "now"'), ['"Fix the bug" --yolo "now"'], 'quoted at both ends, it is still one argument: no flag slips in')
    assert.deepEqual(await started('"a b"'), ['"a b"'])
    assert.deepEqual(await started('keep C:\\temp\\ and C:\\my files\\'), ['keep C:\\temp\\ and C:\\my files\\'], 'backslashes, also at the end')
    assert.deepEqual(await started('\x1b[31mred\x1b[0m words\x03 and\x07 more'), ['red words and more'], 'colors and control keys are not passed on')
  } finally {
    await hub.dispose()
  }
})

test('a terminal task ended or let go leaves nothing behind, and does not wait for a reply it cannot take', async () => {
  const saved = []
  const records = { all: () => [...saved], add: (record) => saved.push(record) }
  const backend = new T.TerminalBackend({ runner: 'term-fake', name: 'Fake', command: command() })
  const hub = new T.RunnerHub({ backends: [backend], changed() {}, records })
  try {
    const view = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Short' })
    await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the agent to start')
    assert.deepEqual(saved, [], 'no record to pick it up again: it ends with its program')
    await hub.stop(view.key)
    await until(async () => (await seen(hub, view.key))?.state === 'stopped', 'Ctrl+C to stop it')
    assert.equal(backend.running, 0, 'the backend let go of it')
    assert.equal(T.needsYou(await seen(hub, view.key)), false, 'not waiting for a reply')
    assert.equal(new T.Attention().look(hub.attention()).waiting, 0, 'nor counted on the tray')
    // The agent removed while a task of it runs: the task is stopped, not working for ever.
    const running = await hub.start({ runner: 'term-fake', folder: scratch(), prompt: 'Long' })
    await until(() => plain(hub.terminalRead(running.key).text).includes('ready>'), 'the second to start')
    await hub.removeBackend('term-fake')
    await until(async () => (await seen(hub, running.key))?.state === 'stopped', 'it to be stopped')
    assert.deepEqual(hub.busy(), [], 'nothing busy is left to ask about at quit')
  } finally {
    await hub.dispose()
  }
})

// Claude Code draws on the other screen and asks for the mouse once, when it starts. A window that opens its screen later is sent only
// the last part of what it printed (the last 512 KB), so the modes are told to it again, as the program had them where that part begins:
// else the wheel would scroll nothing until the program set them again (a key made it).
test('the modes a program set on its terminal are told again to a window that opens the screen later', () => {
  const modes = new T.TerminalModes()
  // As Claude Code's own screen starts: win32 input mode (not kept), focus reports, bracketed paste, the other screen, the mouse.
  modes.feed('\x1b[?9001h\x1b[?1004h\x1b[?25l\x1b[2J\x1b[?2004h\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?25h')
  assert.equal(modes.restore(), '\x1b[?1049h\x1b[?1004h\x1b[?2004h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h', 'the other screen first, then the rest as they were set; cursor and win32 modes are not kept')
  modes.feed('\x1b[?1000l\x1b[?1002;1003l')
  assert.equal(modes.restore(), '\x1b[?1049h\x1b[?1004h\x1b[?2004h\x1b[?1006h', 'a mode the program cleared is not told again')
  modes.feed('\x1b[?1049l')
  assert.equal(modes.restore(), '\x1b[?1004h\x1b[?2004h\x1b[?1006h', 'back on the first screen, the other is not asked for')
  // Several modes in one sequence; one that arrives in two parts; the last mouse mode set is the last told.
  const more = new T.TerminalModes()
  more.feed('\x1b[?1000;1006h\x1b[?10')
  more.feed('49h\x1b[?1003h\x1b[?1000h')
  assert.equal(more.restore(), '\x1b[?1049h\x1b[?1006h\x1b[?1003h\x1b[?1000h')
  // A reset, full or soft, clears them.
  more.feed('\x1bc')
  assert.equal(more.restore(), '')
  more.feed('\x1b[?2004h\x1b[!p')
  assert.equal(more.restore(), '')
  more.feed('plain words, ESC alone \x1b')
  more.feed('and more')
  assert.equal(more.restore(), '', 'words, and an escape that begins nothing, set nothing')
})

test('what is cut from the start of a long print is not cut inside a sequence', () => {
  const text = 'abc\x1b[?1049hdef\x1b]0;a title\x07ghi\x1bcjk'
  assert.equal(T.safeCut(text, 5), 11, 'a cut inside a mode sequence goes on to its end')
  assert.equal(T.safeCut(text, 3), 3, 'a cut just before one leaves it whole')
  assert.equal(T.safeCut(text, 11), 11, 'a cut just after one is where it is')
  assert.equal(T.safeCut(text, 16), 26, 'a cut inside a window title goes on to its end')
  assert.equal(T.safeCut(text, 30), 31, 'a cut between ESC and the letter of a reset goes on past it')
  assert.equal(T.safeCut('plain words only', 6), 6, 'words are cut where asked')
})

test('a terminal task sends a window that opens late the modes its program set, ahead of the last part of what it printed', () => {
  const pty = { pid: 1, onData: (listen) => { pty.print = listen }, onExit() {}, write() {}, resize() {}, kill() {} }
  const task = new T.TerminalTask('term-fake', 'modes', 'Modes', scratch(), 'Fake', pty, undefined, () => {}, () => {})
  let printedInAll = 0
  const print = (data) => { printedInAll += data.length; pty.print(data) }
  print('\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h')
  print('the first screen\r\n')
  assert.equal(task.read().text, '\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004hthe first screen\r\n', 'all of it kept: sent as it was, nothing told twice')
  for (let n = 0; n < 30; n++) print('x'.repeat(20_000) + '\r\n')
  const late = task.read()
  assert.ok(!late.text.includes('the first screen'), 'the start is no longer kept')
  assert.ok(late.text.startsWith('\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h'), 'but what the program set there is told again, first: ' + JSON.stringify(late.text.slice(0, 60)))
  assert.ok(late.text.length <= 512 * 1024 + 64, 'the last 512 KB and the modes')
  assert.equal(late.end, printedInAll, 'where it ends is all it printed, however much is kept')
  // The program leaves the other screen: where the kept part begins it was still on it, and the part kept says it left.
  print('\x1b[?1049l\x1b[?1000l' + 'y'.repeat(20_000) + '\r\n')
  assert.ok(task.read().text.includes('\x1b[?1049l'), 'the leaving is in what is kept')
  // Cut inside a sequence: what is kept does not start with its tail.
  const cutting = { pid: 2, onData: (listen) => { cutting.print = listen }, onExit() {}, write() {}, resize() {}, kill() {} }
  const other = new T.TerminalTask('term-fake', 'cut', 'Cut', scratch(), 'Fake', cutting, undefined, () => {}, () => {})
  cutting.print('\x1b[?1049h' + 'z'.repeat(512 * 1024 - 3))
  const cut = other.read().text
  assert.equal(cut.slice(0, 8), '\x1b[?1049h', 'the mode is told')
  assert.equal(cut.slice(8, 12), 'zzzz', 'and the part kept does not start with the tail of the sequence the cut fell in: ' + JSON.stringify(cut.slice(0, 24)))
})

test('the words of a command started through cmd.exe are taken out with the flag that held them', () => {
  assert.deepEqual(T.withoutTaskWords(['--message', '{task}']), [])
  assert.deepEqual(T.withoutTaskWords(['-p', '{task}', '--verbose']), ['--verbose'])
  assert.deepEqual(T.withoutTaskWords(['--message={task}', '--model', 'x']), ['--model', 'x'])
  assert.deepEqual(T.withoutTaskWords(['--model=x', '{task}']), ['--model=x'], 'a flag with its own value stays')
  assert.deepEqual(T.withoutTaskWords(['run', '{task}']), ['run'], 'a word that is not a flag stays')
  assert.equal(T.windowsArg('plain'), 'plain')
  assert.equal(T.windowsArg(''), '""')
  assert.equal(T.windowsArg('"a b"'), '"\\"a b\\""')
  assert.equal(T.windowsArg('C:\\my files\\'), '"C:\\my files\\\\"')
  assert.equal(T.cleanWords('a\x1b]0;title\x07b\x1b[1;31mc\r\nd\te\x7f'), 'abc\r\nd\te')
})

test('an npm or pnpm shim starts what it names, without cmd.exe, so the words go in its command (Windows)', { skip: process.platform !== 'win32' }, async () => {
  const dir = scratch()
  const { cpSync, mkdirSync, writeFileSync } = await import('node:fs')
  mkdirSync(path.join(dir, 'node_modules', 'fake', 'bin'), { recursive: true })
  cpSync(agent, path.join(dir, 'node_modules', 'fake', 'bin', 'fake.mjs'))
  const npm = path.join(dir, 'fake.cmd')
  writeFileSync(npm, '@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST "%dp0%\\node.exe" (\r\n  SET "_prog=%dp0%\\node.exe"\r\n) ELSE (\r\n  SET "_prog=node"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\\node_modules\\fake\\bin\\fake.mjs" %*\r\n')
  const pnpm = path.join(dir, 'fake-pnpm.cmd')
  writeFileSync(pnpm, '@SETLOCAL\r\n@IF EXIST "%~dp0\\node.exe" (\r\n  "%~dp0\\node.exe"  "%~dp0\\node_modules\\fake\\bin\\fake.mjs" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  "%~dp0\\node_modules\\fake\\bin\\fake.mjs" %*\r\n)\r\n')
  const other = path.join(dir, 'other.cmd')
  writeFileSync(other, `@ECHO off\r\n"${process.execPath}" "${agent}" %*\r\n`)
  assert.deepEqual((await T.shimTarget(npm)).at(-1), path.join(dir, 'node_modules', 'fake', 'bin', 'fake.mjs'))
  assert.deepEqual((await T.shimTarget(pnpm)).at(-1), path.join(dir, 'node_modules', 'fake', 'bin', 'fake.mjs'))
  assert.equal(await T.shimTarget(other), null, 'any other .cmd is not read for what it starts')
  const startedWith = async (cmd, rest, prompt) => {
    const backend = new T.TerminalBackend({ runner: 'term-fake', name: 'Fake', command: `"${cmd}" ${rest}` })
    const hub = new T.RunnerHub({ backends: [backend], changed() {} })
    try {
      const view = await hub.start({ runner: 'term-fake', folder: scratch(), prompt })
      await until(() => plain(hub.terminalRead(view.key).text).includes('ready>'), 'the agent to start')
      const line = plain(hub.terminalRead(view.key).text).split(/\r?\n/).find((text) => text.startsWith('started with'))
      return { args: JSON.parse(line.slice('started with '.length)), words: view.words }
    } finally {
      await hub.dispose()
    }
  }
  assert.deepEqual(await startedWith(npm, '--message {task}', 'Fix "it" & more'), { args: ['--message', 'Fix "it" & more'], words: undefined }, 'npm: the words are in its command')
  assert.deepEqual(await startedWith(pnpm, '-p {task}', 'Fix it'), { args: ['-p', 'Fix it'], words: undefined }, 'pnpm too')
  assert.deepEqual(await startedWith(other, '-p {task} --verbose', 'Fix it'), { args: ['--verbose'], words: 'Fix it' }, 'any other .cmd: cmd.exe, the words wait, and the flag goes with them')
})

test('what Windows cannot start as a program is refused before a terminal is made for it', { skip: process.platform !== 'win32' }, async () => {
  const backend = new T.TerminalBackend({ runner: 'term-script', name: 'Script', command: `"${agent}" {task}` })
  await assert.rejects(backend.start({ folder: scratch(), prompt: 'x' }), /Script cannot be started: fake-terminal-agent\.mjs is not a program/)
  assert.equal(backend.running, 0)
})

test('an agent whose program is not on this computer is not installed, and says so when started', async () => {
  const backend = new T.TerminalBackend({ runner: 'term-none', name: 'Nowhere', command: 'togle-agent-that-is-not-here {task}' })
  assert.deepEqual(await backend.detect(), { installed: false })
  await assert.rejects(backend.start({ folder: scratch(), prompt: 'x' }), /Nowhere is not on this computer: togle-agent-that-is-not-here was not found/)
})
