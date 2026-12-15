// Run with node scripts/render-geni.cjs. Render the exact desktop paths,
// gradients and individual orbit layers for native mobile animation.
const fs = require('node:fs')
const path = require('node:path')
const root = path.resolve(__dirname, '..')
if (!process.versions.electron) {
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  const result = require('node:child_process').spawnSync(require('electron'), [__filename],
    { env, cwd: root, windowsHide: true, stdio: 'inherit' })
  if (result.error) throw result.error
  process.exitCode = result.status ?? 1
} else {
  const { app, BrowserWindow } = require('electron')
  const renderer = path.join(root, 'src/renderer/src')
  const icons = fs.readFileSync(path.join(renderer, 'Icon.tsx'), 'utf8')
  const css = fs.readFileSync(path.join(renderer, 'geni/geni.css'), 'utf8')
  const paths = new Map(Array.from(icons.matchAll(/(geni\w+): <path d="([^"]+)"/g), match => [match[1], match[2]]))
  const svg = (name, width = 1.8) => {
    if (!paths.has(name)) throw Error('Missing icon ' + name)
    return `<svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="${width}"
      stroke-linecap="round" stroke-linejoin="round"><path d="${paths.get(name)}"/></svg>`
  }
  app.disableHardwareAcceleration()
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.setPath('userData', path.join(root, 'test/.work/geni-art'))
  app.whenReady().then(async () => {
    const layers = ['geniBase', 'geniOrbit', 'geniInner', 'geniOuter', 'geniSpark']
    const icons = [...paths.keys()].filter(name => name !== 'geniSpark')
    const art = layers.map((name, i) =>
      `<div><span class="g-mark" data-state="online" data-layer="${i}"><span></span><span></span><span></span>${svg('geniSpark')}</span></div>`)
    const html = `<!doctype html><style>${css}
      * { box-sizing:border-box; animation:none !important }
      body { display:grid; grid-template-columns:repeat(4,32px); zoom:6; background:transparent; color:white; margin:0 }
      body > div { overflow:hidden; width:32px; height:32px; display:grid; place-items:center }
      .g-mark { width:21px }
      .g-mark:not([data-layer="0"]) { background:none; box-shadow:none }
      .g-mark > * { visibility:hidden }
      ${layers.slice(1).map((_, i) => `.g-mark[data-layer="${i+1}"] > :nth-child(${i+1}) {visibility:visible}`).join('\n')}
    </style>${art.join('')}${icons.map(name => '<div>' + svg(name, name === 'geniPause' ? 2.8 : 1.8) + '</div>').join('')}`
    const names = [...layers, ...icons]
    const size = 192
    const win = new BrowserWindow({ width: size * 4, height: size * Math.ceil(names.length / 4), show: false, useContentSize: true,
      transparent: true, frame: false, webPreferences: { offscreen: true, backgroundThrottling: false } })
    await win.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(html))
    await win.webContents.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))')
    const image = await win.webContents.capturePage()
    const assets = path.join(root, 'mobile/assets/icons')
    for (const [i, name] of names.entries()) {
      const line = icons.includes(name)
      const pad = line ? 24 : 0
      const crop = size - pad * 2
      const tile = image.crop({ x: size * (i % 4) + pad, y: Math.floor(i / 4) * size + pad, width: crop, height: crop })
      const data = tile.toBitmap()
      if (data.length !== 4 * crop * crop || data[3] || !data.some((v, k) => k % 4 === 3 && v > 100)) {
        throw Error('Invalid transparent layer ' + name)
      }
      fs.writeFileSync(path.join(assets, name + '.png'), tile.toPNG())
    }
    console.log('Rendered ' + names.length + ' Geni assets')
    app.exit(0)
  }).catch(error => { console.error(error); app.exit(1) })
}
