// Compare raw app pixels from a stationary, disposable terminal. The clock,
// navigation, system bars and header are deliberately outside this region.
// Keep all images in memory. No screen content is printed or written.
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {setTimeout as delay} from 'node:timers/promises'

function image(executable, serial) {
  const raw = execFileSync(executable, ['-s', serial, 'exec-out', 'screencap'],
    {windowsHide: true, maxBuffer: 48 * 1024 * 1024, timeout: 10_000})
  const width = raw.readUInt32LE(0)
  const height = raw.readUInt32LE(4)
  const start = raw.length - width * height * 4
  assert([12, 16].includes(start), 'Expected a 32-bit LDPlayer screenshot')
  const pixels = raw.subarray(start + 4 * width * Math.floor(height * .14),
    start + 4 * width * Math.floor(height * .86))
  return {width, height, pixels}
}

function changed(first, next) {
  const {width, height, pixels} = first
  assert.equal(next.width, width)
  assert.equal(next.height, height)
  let left = width, top = height, right = 0, bottom = 0, count = 0
  for (let i = 0; i < pixels.length; i += 4) {
    if (pixels.readUInt32LE(i) === next.pixels.readUInt32LE(i)) continue
    const x = (i / 4) % width
    const y = Math.floor(i / (4 * width))
    left = Math.min(x, left)
    top = Math.min(y, top)
    right = Math.max(x, right)
    bottom = Math.max(y, bottom)
    count++
  }
  const cols = right + 1 - left, rows = bottom + 1 - top
  assert(count > 4 && cols < width / 12 && rows < height / 16,
    'Only a single cursor should change on a quiet terminal')
  return [cols, rows]
}

export async function checkTerminalBlink(executable, serial, checkFocus) {
  checkFocus()
  const base = image(executable, serial)
  let alternate, bounds, phase = false, flips = 0
  const started = performance.now()
  while (performance.now() - started < 8_000 && flips < 4) {
    await delay(90)
    checkFocus()
    const next = image(executable, serial)
    const other = !base.pixels.equals(next.pixels)
    if (other && !alternate) {
      bounds = changed(base, next)
      alternate = next
    }
    assert(!other || alternate.pixels.equals(next.pixels), 'Surrounding text changed between cursor blinks')
    if (other !== phase) {
      phase = other
      flips++
    }
  }
  assert.equal(flips, 4, 'The active Android terminal must blink without any new output')
  console.log('LDPlayer showed two full cursor cycles within a stable ' + bounds.join('×') + ' pixel area.')
}
