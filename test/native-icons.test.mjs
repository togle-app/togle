// The Rust apps have the icon from build/icon.svg. Run npm run icons after a change to it.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { test } from 'node:test'

const { androidIcon } = createRequire(import.meta.url)('../scripts/android-icon.cjs')
const read = (file, encoding) => readFileSync(new URL('../' + file, import.meta.url), encoding)
const text = file => read(file, 'utf8').replaceAll('\r\n', '\n')

test('the Android drawings come from the current icon', () => {
  const drawings = Object.entries(androidIcon(text('build/icon.svg')))
  assert.equal(drawings.length, 3)
  for (const [name, drawing] of drawings) {
    assert.equal(text('native/android-replay/android/src/main/res/' + name), drawing)
  }
  assert.throws(() => androidIcon('<svg><circle cx="1" cy="1" r="1"/></svg>'), /expects a tile/)
})

test('the Mac icon names each picture by its size', () => {
  const icon = read('build/icon.icns')
  assert.equal(icon.toString('latin1', 0, 4), 'icns')
  assert.equal(icon.readUInt32BE(4), icon.length)
  const pictures = []
  for (let at = 8; at < icon.length; at += icon.readUInt32BE(at + 4)) {
    // The width of a PNG picture is 16 bytes from its start.
    pictures.push([icon.toString('latin1', at, at + 4), icon.readUInt32BE(at + 24)])
  }
  assert.deepEqual(pictures, [['ic11', 32], ['ic12', 64], ['ic07', 128], ['ic08', 256], ['ic09', 512]])
})

test('the iPhone icon has no alpha channel, which the App Store refuses', () => {
  const picture = read('native/android-replay/ios/Images.xcassets/AppIcon.appiconset/Togle.png')
  assert.deepEqual([picture.readUInt32BE(16), picture.readUInt32BE(20)], [1024, 1024])
  assert.equal(picture[25], 2, 'RGB')
})
