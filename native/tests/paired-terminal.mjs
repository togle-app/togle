// Disposable local or VPS hosts. No provider account or real agent is used.
// Measure IPC acceptance and confirmed terminal output separately. Network
// latency varies by route, so only test the order and contents of the bytes.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'

// The same relay, membership checks and terminal protocol as the VPS test,
// with both ends on one computer to remove the network round trip. ConPTY
// interprets control sequences, so use printable keys for the local burst.
export async function checkLocalTerminal({client, share, connectComputer, until, stopFixture}) {
  const program = join(share, 'live-echo.cjs')
  await writeFile(program, String.raw`
    const keys = 'abcdefghijklmnop'
    const expected = '!' + keys + '0123456789ABCDEF'.repeat(2)
    let at = 0
    process.stdin.setRawMode(true)
    process.stdin.on('data', chunk => {
      for (const key of chunk.toString()) {
        if (expected[at++] !== key) {
          console.log('INPUT MISMATCH')
          process.exitCode = 1
          return
        }
        if (at === 1) console.log('READY FOR KEYS')
        else if (at <= keys.length + 1) console.log('RECEIVED-' + key)
        else if (at === expected.length) console.log('BURST RECEIVED')
      }
    })
    console.log('RAW MODE')
  `)
  await connectComputer(async ({peer, peerId, hostId}) => {
    const start = await client.call('start', {program:process.execPath, args:[program], folder:share})
    assert.equal(start.result, 'started')
    const session = start.data.id
    try {
      await until(async () => {
        const output = await client.call('read', {session, after:0})
        return Buffer.from(output.data.bytes).toString().includes('RAW MODE')
      }, 'the disposable echo program is listening')
      for (const grant of ['chat', 'terminal']) {
        const result = await client.call('set_device_' + grant, {device:peerId, enabled:true})
        assert.equal(result.result,'device_setup')
      }
      const wait = ticket => until(async () => {
        const reply = await peer.call('device_read', {ticket})
        if (reply.result !== 'device_read_pending') return reply
      }, 'the local peer gets its live terminal')
      await checkLiveTerminal({owner:peer, device:hostId, task:String(session), wait, local:true})
    } finally {
      await stopFixture(client, session)
    }
  })
}

export async function checkLiveTerminal({owner, device, task, wait, local = false}) {
  const route = local ? 'Loopback' : 'VPS'
  const open = await owner.call('open_paired_terminal', {device, task, live:true})
  assert.equal(open.result, 'device_read_ticket')
  const reply = await wait(open.data)
  assert.equal(reply.result, 'paired_terminal')
  const live = reply.data.live === true
  if (local || process.env.TOGLE_NATIVE_TEST_VPS_BUILD) assert(live, 'Current hosts must support live updates')
  const handle = reply.data.handle
  const followTimes = []
  const call = async request => {
    const start = performance.now()
    const result = await owner.call('paired_terminal', {handle, request})
    if (request.kind === 'follow') followTimes.push(performance.now() - start)
    return result
  }
  const request = async note => {
    const response = await call(note)
    return response.result === 'device_read_ticket' ? wait(response.data) : response
  }
  let received
  let status = reply.data.agent_status
  const input = async text => {
    const accepted = await request({kind:'input', text})
    assert.equal(accepted.result, live ? 'ok' : 'paired_terminal')
    if (!live) received = accepted
  }
  const shown = async (marker, expected) => {
    const start = performance.now()
    let matched
    while (performance.now() - start < 12_000) {
      const result = received ?? await request({kind:live ? 'follow' : 'read'})
      received = undefined
      if (result.result !== 'device_read_pending') {
        assert.equal(result.result, 'paired_terminal')
        assert(!result.data.input_notice && !result.data.input_refused, 'The paired host refused the test input')
        status = result.data.agent_status ?? status
        const screen = result.data.screen
        if (screen) {
          assert(!screen.ansi.includes('INPUT MISMATCH'), 'The PTY received unexpected bytes')
          if (screen.ansi.includes(marker)) matched = screen
        }
        if (matched && (!expected || expected === status)) return matched
      }
      await delay(8)
    }
    assert.fail('Timed out waiting for ' + marker +
      (expected ? ' with ' + expected + ' status, got ' + status + ', matched screen ' + !!matched : ''))
  }

  try {
    await input(local ? '!' : 'terminal-probe\r')
    await shown('READY FOR KEYS')
    const accepted = []
    const confirmed = []
    for (const key of 'abcdefghijklmnop') {
      const start = performance.now()
      await input(key)
      accepted.push(performance.now() - start)
      await shown('RECEIVED-' + key)
      confirmed.push(performance.now() - start)
    }
    const percentile = (times, fraction = 0.5) =>
      times.toSorted((a,b) => a-b)[Math.min(times.length - 1, Math.floor(times.length * fraction))].toFixed(1)
    console.log(route + ' terminal, 16 keys. Median ' + (live ? 'local acceptance ' : 'legacy sync ') + percentile(accepted) +
      ' ms, confirmed PTY output ' + percentile(confirmed) + ' ms.')
    if (live) console.log('Local follow IPC p95 ' + percentile(followTimes, .95) + ' ms, slowest ' +
      percentile(followTimes, 1) + ' ms, slowest key acceptance ' + percentile(accepted, 1) + ' ms.')

    // No host echo between these writes. Split a composed character across
    // events, and interleave wide text, cursor motion and Backspace. The
    // scripted PTY advances only after receiving every byte exactly once.
    const burst = local ? [...'0123456789ABCDEF'.repeat(2)] :
      Array(4).fill(['e', '\u0301', '雪', '📱', '\x1b[D', '\x7f', '\x1b[C', '!']).flat()
    const started = performance.now()
    if (live) {
      for (const event of burst) await input(event)
    } else {
      await input(burst.join(''))
    }
    const queued = performance.now() - started
    await shown('BURST RECEIVED')
    if (live) console.log(route + ' burst, ' + burst.length + ' events queued in ' + queued.toFixed(1) +
      ' ms, exact bytes confirmed in ' + (performance.now() - started).toFixed(1) + ' ms.')
    if (local) return
    await input('雪📱')
    await shown('HISTORY READY')
    const page = await call({kind:'history', rows:70})
    assert.equal(page.result, 'device_read_ticket')
    // The live input queue must stay usable while a page is being fetched.
    if (live) await input('?')
    const earlier = await wait(page.data)
    assert.equal(earlier.result, 'paired_terminal')
    assert.equal(earlier.data.screen.history, 70)
    assert(earlier.data.screen.ansi.includes('scroll row'))
    if (!live) await input('?')
    const mouse = await shown('READY FOR MOUSE')
    if (mouse.wheel || live) assert.equal(mouse.wheel, 'mouse')
    await input('x'.repeat(4086))
    await input('\x1b[<0;31;7M\x1b[<0;31;7m')
    await input('\x1b[<64;31;7M\x1b[3~\r')
    await shown('TERMINAL PROBE COMPLETE')
    console.log('Exact input on the VPS across a history request, Unicode, a paste, a mouse click, scrolling and Delete.')
    if (process.env.TOGLE_NATIVE_TEST_VPS_BUILD || status) {
      await input('status-probe\r')
      for (const state of ['working', 'waiting', 'working']) {
        await shown(state === 'waiting' ? 'Question 1/1' : 'Working (', state)
        await input('.')
      }
      await shown('STATUS PROBE COMPLETE', 'ready')
      console.log('The paired terminal followed Working, Waiting for you, Working, then Ready for review.')
    }
  } finally {
    await call({kind:'close'})
  }
}
