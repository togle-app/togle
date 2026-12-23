// Rasterize the vector master, then build native sizes. No fonts, network service or image dependencies.
const { app, BrowserWindow } = require('electron')
const fs = require('node:fs')
const path = require('node:path')
const { androidIcon } = require('./android-icon.cjs')

const root = path.resolve(__dirname, '..')
const build = path.join(root, 'build')
const android = path.join(root, 'native/android-replay/android/src/main/res')
const svg = fs.readFileSync(path.join(build, 'icon.svg'), 'utf8')
const data = path.join(root, 'test', '.work', 'icons-' + process.pid)
fs.mkdirSync(data, { recursive: true })
app.setPath('userData', data)
app.on('window-all-closed', () => {})
const timeout = setTimeout(() => { console.error('Icon rendering timed out'); app.exit(1) }, 20000)

// A part of an .icns file: its name, its length with this header, and the data.
function icnsBlock(name, data) {
  const header = Buffer.alloc(8, name)
  header.writeUInt32BE(header.length + data.length, 4)
  return Buffer.concat([header, data])
}

app.whenReady().then(async () => {
  const window = new BrowserWindow({
    show: false, frame: false, transparent: true, backgroundColor: '#00000000', width: 1024, height: 1024,
    webPreferences: { offscreen: true, backgroundThrottling: false, sandbox: true }
  })
  const html = '<!doctype html><style>html,body{margin:0;width:100%;height:100%;overflow:hidden;background:transparent}svg{width:100%;height:100%;display:block}</style>' + svg
  await window.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(html))
  await window.webContents.executeJavaScript('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
  const master = await window.webContents.capturePage()
  const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024]
  const images = new Map()
  for (const size of sizes) {
    const image = master.resize({ width: size, height: size, quality: 'best' })
    const dimensions = image.getSize()
    if (dimensions.width !== size || dimensions.height !== size) throw new Error('Wrong icon dimensions at ' + size)
    images.set(size, image.toPNG())
  }
  fs.writeFileSync(path.join(build, 'icon.png'), images.get(1024))
  fs.writeFileSync(path.join(build, 'icon-32.png'), images.get(32))
  // ICO entries contain their original PNG data, retaining alpha and high-DPI sizes.
  const entries = sizes.filter(size => size <= 256)
  const header = Buffer.alloc(6 + 16 * entries.length)
  header.writeUInt16LE(1, 2)
  header.writeUInt16LE(entries.length, 4)
  let offset = header.length
  for (const [i, size] of entries.entries()) {
    const at = 6 + i * 16
    const png = images.get(size)
    header[at] = header[at + 1] = size === 256 ? 0 : size
    header.writeUInt16LE(1, at + 4)
    header.writeUInt16LE(32, at + 6)
    header.writeUInt32LE(png.length, at + 8)
    header.writeUInt32LE(offset, at + 12)
    offset += png.length
  }
  fs.writeFileSync(path.join(build, 'icon.ico'), Buffer.concat([header, ...entries.map(size => images.get(size))]))
  // 1024 pixels would more than double the file, for the largest preview in Finder alone.
  const mac = { ic11: 32, ic12: 64, ic07: 128, ic08: 256, ic09: 512 }
  fs.writeFileSync(path.join(build, 'icon.icns'),
    icnsBlock('icns', Buffer.concat(Object.entries(mac).map(([name, size]) => icnsBlock(name, images.get(size))))))
  for (const [name, drawing] of Object.entries(androidIcon(svg))) {
    fs.mkdirSync(path.dirname(path.join(android, name)), { recursive: true })
    fs.writeFileSync(path.join(android, name), drawing)
  }
  console.log('Created icon.png, icon-32.png, icon.ico, icon.icns and the Android drawings from build/icon.svg.')
  window.destroy()
  clearTimeout(timeout)
  app.quit()
}).catch(error => { console.error(error.stack); app.exit(1) })
