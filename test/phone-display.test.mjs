import { test } from 'node:test'
import assert from 'node:assert/strict'
import headless from '@xterm/headless'
import { PhoneDisplay, TerminalModes, TerminalScreen } from './.build/togle.mjs'

async function screens(t, opening, cols = 12, codex = false) {
  const source = new TerminalScreen(100, 30)
  const modes = new TerminalModes()
  modes.feed(opening)
  source.write(opening)
  let change
  const display = await new PhoneDisplay(source, modes, { cols, rows: 20 }, codex).open(listener => {
    change = listener
    return () => { change = undefined }
  })
  const phone = new headless.Terminal({ ...display.size(), allowProposedApi: true })
  t.after(() => { display.close(); source.close(); phone.dispose() })
  const draw = text => new Promise(resolve => phone.write(text, resolve))
  const first = await display.snapshot()
  await draw(first.text)
  let end = first.end
  return {
    source, phone, display, subscribed: () => !!change,
    line: y => phone.buffer.active.getLine(y).translateToString(true),
    async write(text) {
      const updated = new Promise(resolve => {
        const stop = display.onOutput(() => { stop(); resolve() })
      })
      modes.feed(text)
      source.write(text)
      change()
      await updated
      const next = display.read()
      const delta = next.text.slice(end - next.start)
      end = next.end
      await draw(delta)
      return delta
    }
  }
}

test('Codex on a phone keeps the prompt separate from full-width rules and drops desktop footer padding', async t => {
  // ConPTY flags the row after a divider as wrapped even when Codex starts
  // a new control there. Include the literal wrap, not a CRLF.
  const rule = '─'.repeat(100)
  const opening = '\x1b[?2004hReview the account settings before saving a change.\r\n' +
    rule + '› \x1b[2mAsk Codex to do anything\x1b[0m\r\n' + rule +
    '  gpt · project\r\n  ← for agents' + ' '.repeat(68) + 'Persistent\r\n\x1b[3;3H'
  const view = await screens(t, opening, 32, true)
  assert.equal(view.line(0), 'Review the account settings')
  assert.equal(view.line(1), 'before saving a change.')
  assert.equal(view.line(2), '─'.repeat(32))
  assert.equal(view.line(3), '› Ask Codex to do anything')
  assert.equal(view.phone.buffer.active.cursorY, 3)
  assert.equal(view.phone.buffer.active.cursorX, 2)
  assert.equal(view.line(4), '─'.repeat(32))
  assert.equal(view.line(5), '  gpt · project')
  assert.equal(view.line(6), '  ← for agents')
  assert.equal(view.line(7), 'Persistent')
  assert.equal(view.display.keys('\x1b[<64;3;4M'), '\x1b[<64;3;3M')
  assert.deepEqual((await view.source.read()).size, {cols:100, rows:30})
})

test('a Codex phone view trims desktop filler, aligns continuations, and maps scroll back to the original row', async t => {
  const divider = '─'.repeat(100)
  const opening = [
    '  • Check the session name and account.', '', '', '', '  Next paragraph.',
    '', '', '', '', '', '• Working (4s • esc to interrupt)', '', divider,
    '› A draft', '', '', '', '  still here', divider, '  C:\\users\\work\\project\\example\\file.ts'
  ].join('\r\n') + '\x1b[18;13H'
  const view = await screens(t, opening, 24, true)
  assert.equal(view.line(0), '  • Check the session')
  assert.equal(view.line(1), '    name and account.')
  assert.equal(view.display.keys('\x1b[<64;5;2M'), '\x1b[<64;23;1M')
  assert.equal(view.line(5), '  Next paragraph.')
  assert.equal(view.line(7), '• Working (4s • esc to')
  assert.equal(view.line(8), '  interrupt)')
  assert.equal(view.line(10), '─'.repeat(24))
  assert.equal(view.line(11), '› A draft')
  assert.equal(view.line(15), '  still here')
  assert.equal(view.phone.buffer.active.cursorY, 15)
  assert.equal(view.phone.buffer.active.cursorX, 12)
  assert.equal(view.display.keys('\x1b[<65;8;16M'), '\x1b[<65;8;18M')
  assert.equal(view.line(17), '  C:\\users\\work\\project\\')
  assert.equal(view.line(18), 'example\\file.ts')
})

test('the phone wraps shell cells without splitting glyphs or losing the prompt, colors or cursor', async t => {
  const view = await screens(t, '\x1b[31m12345678901界e\u0301nd\x1b[0m\r\nPS> draft')
  assert.equal(view.line(0), '12345678901')
  assert.equal(view.line(1), '界e\u0301nd')
  assert.equal(view.line(2), 'PS> draft')
  assert.equal(view.phone.buffer.active.getLine(1).getCell(0).getFgColor(), 1)
  assert.equal(view.phone.buffer.active.cursorY, 2)
  assert.equal(view.phone.buffer.active.cursorX, 9)
  assert.deepEqual((await view.source.read()).size, { cols: 100, rows: 30 })
  const edit = await view.write('\r\x1b[2KPS> ok')
  assert.ok(!edit.includes('\x1bc') && !edit.includes('12345678901'), 'only the changed row is repainted')
  assert.equal(view.line(2), 'PS> ok')
  assert.equal(view.phone.buffer.active.cursorX, 6)
  view.source.resize(65, 20)
  await view.write('\r\nanother long line')
  assert.equal(view.line(3), 'another long')
  assert.equal(view.line(4), ' line')
  assert.equal(view.phone.cols, 12)
  view.display.close()
  assert.ok(!view.subscribed())
})

test('redrawing an alternate screen clears stale rows and maps wheel input to source coordinates', async t => {
  const view = await screens(t, '\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[?25l0123456789abcdef\r\nprompt')
  assert.equal(view.phone.buffer.active.type, 'alternate')
  assert.equal(view.line(1), 'cdef')
  assert.equal(view.display.keys('\x1b[<64;3;2M\x1b[<65;1;3M'), '\x1b[<64;15;1M\x1b[<65;1;2M')
  assert.equal(view.display.keys('\x1b[D'), '\x1b[D')
  const updated = await view.write('\x1b[H\x1b[2Jnext')
  assert.ok(updated.endsWith('\x1b[?25l'))
  assert.equal(view.line(0), 'next')
  assert.equal(view.line(1), '')
  assert.equal(view.line(2), '')
  await view.write('\x1b[?1049l\x1b[?25hNormal')
  assert.equal(view.phone.buffer.active.type, 'normal')
  assert.equal(view.line(0), 'Normal')
})

test('a shell keeps output scrolled past during a burst, with separate history boundaries for new viewers', async t => {
  const view = await screens(t, 'here', 40)
  const lines = (prefix, count) => Array.from({ length: count }, (_, i) => '\r\n' + prefix + i).join('')
  await view.write(lines('burst-', 48))
  assert.equal(view.line(1), 'burst-0')
  assert.equal(view.line(48), 'burst-47')
  assert.ok(!(await view.source.read()).text.includes('burst-0'), 'desktop snapshots still omit scrollback')
  let change
  const other = await new PhoneDisplay(view.source, new TerminalModes(), { cols: 42, rows: 40 })
    .open(listener => { change = listener; return () => {} })
  t.after(() => other.close())
  assert.ok(!(await other.snapshot()).text.includes('burst-0'), 'an arriving viewer cannot receive earlier output')
  await view.write(lines('visible-', 42))
  const ready = new Promise(resolve => other.onOutput(resolve))
  change()
  await ready
  const snapshot = (await other.snapshot()).text
  assert.ok(!snapshot.includes('burst-0') && snapshot.includes('burst-47') && snapshot.includes('visible-0'))
  await view.write(lines('many-', 220))
  assert.equal(view.line(79), 'many-219')
  assert.equal(view.line(0), 'many-140')
  view.display.close()
  assert.ok(await view.source.inspect(screen => screen.buffer.active.baseY > 0))
  other.close()
  assert.equal(await view.source.inspect(screen => screen.buffer.active.baseY), 0)
})

test('the host filters navigation even when an attached terminal receives input outside the desktop renderer', async t => {
  const source = new TerminalScreen(65, 15)
  t.after(() => source.close())
  source.write('› \x1b[2mAsk Codex to do anything\x1b[0m')
  await source.read()
  assert.equal(source.viewerKeys('codex', '\x1b[D'), '')
  assert.equal(source.viewerKeys('codex', '/agents\r'), '/agents\x05\x15')
  assert.equal(source.viewerKeys('codex', 'edit\x1b[D'), 'edit\x1b[D')
  assert.equal(source.viewerKeys('shell', '\x1b[D'), '\x1b[D')
})
