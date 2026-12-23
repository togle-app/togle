// Makes the icons of every app from build/icon.svg. Run `npm run icons` after a change to it.
import fs from 'node:fs'
import path from 'node:path'
import { createRequire } from 'node:module'
import { Resvg } from '@resvg/resvg-js'

const { androidIcon } = createRequire(import.meta.url)('./android-icon.cjs')
const root = path.resolve(import.meta.dirname, '..')
const build = path.join(root, 'build')
const android = path.join(root, 'native/android-replay/android/src/main/res')
const svg = fs.readFileSync(path.join(build, 'icon.svg'), 'utf8')
const picture = size => new Resvg(svg, { fitTo: { mode: 'width', value: size } }).render().asPng()

// A Windows icon keeps the PNG of every size, so it has transparency on every display.
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
const pictures = sizes.map(picture)
const header = Buffer.alloc(6 + 16 * sizes.length)
header.writeUInt16LE(1, 2)
header.writeUInt16LE(sizes.length, 4)
let offset = header.length
for (const [i, size] of sizes.entries()) {
  const at = 6 + i * 16
  header[at] = header[at + 1] = size === 256 ? 0 : size
  header.writeUInt16LE(1, at + 4)
  header.writeUInt16LE(32, at + 6)
  header.writeUInt32LE(pictures[i].length, at + 8)
  header.writeUInt32LE(offset, at + 12)
  offset += pictures[i].length
}
fs.writeFileSync(path.join(build, 'icon.ico'), Buffer.concat([header, ...pictures]))

// A part of a Mac icon has its name, its length with this header, and the data.
function part(name, data) {
  const head = Buffer.alloc(8, name)
  head.writeUInt32BE(head.length + data.length, 4)
  return Buffer.concat([head, data])
}
// 1024 pixels would more than double the file, for the largest preview in Finder alone.
const mac = { ic11: 32, ic12: 64, ic07: 128, ic08: 256, ic09: 512 }
fs.writeFileSync(path.join(build, 'icon.icns'),
  part('icns', Buffer.concat(Object.entries(mac).map(([name, size]) => part(name, picture(size))))))

for (const [name, drawing] of Object.entries(androidIcon(svg))) {
  fs.mkdirSync(path.dirname(path.join(android, name)), { recursive: true })
  fs.writeFileSync(path.join(android, name), drawing)
}
console.log('Created icon.ico, icon.icns and the Android drawings from build/icon.svg.')
