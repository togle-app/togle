// Builds this design into one offline file: dist-prototype/togle-opus-design.html.
// node docs/prototype/opus/build.mjs [other output path]
import { build } from 'vite'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

process.env.NODE_ENV = 'production'
const here = dirname(fileURLToPath(import.meta.url))
const root = resolve(here, '../../..')
const target = resolve(process.argv[2] ?? resolve(root, 'dist-prototype/togle-opus-design.html'))

const result = await build({
  root: here, configFile: false, publicDir: false, logLevel: 'warn',
  define: { 'process.env.NODE_ENV': '"production"' },
  build: {
    write: false, cssCodeSplit: false, modulePreload: false, target: 'es2023',
    rolldownOptions: { input: resolve(here, 'src/main.jsx'), output: { format: 'iife' } }
  }
})
const files = [result].flat().flatMap(part => part.output)
const chunks = files.filter(file => file.type === 'chunk')
if (chunks.length !== 1) throw new Error('Expected one script, got ' + chunks.length)
const js = chunks[0].code.replaceAll('</script', '<\\/script')

const font = path => 'data:font/woff2;base64,' + readFileSync(resolve(root, 'node_modules/@fontsource-variable', path)).toString('base64')
const faces = `@font-face{font-family:'Inter Variable';font-weight:100 900;font-display:block;src:url(${font('inter/files/inter-latin-wght-normal.woff2')}) format('woff2')}
@font-face{font-family:'Bricolage Grotesque Variable';font-weight:200 800;font-display:block;src:url(${font('bricolage-grotesque/files/bricolage-grotesque-latin-wght-normal.woff2')}) format('woff2')}`
const css = faces + '\n' + files.filter(file => file.fileName.endsWith('.css')).map(file => file.source).join('\n')
if (/<\/style/i.test(css)) throw new Error('Unexpected style terminator')

const icon = 'data:image/svg+xml;base64,' + readFileSync(resolve(root, 'build/icon.svg')).toString('base64')
const hash = text => `'sha256-${createHash('sha256').update(text).digest('base64')}'`
const policy = `default-src 'none'; script-src ${hash(js)}; style-src ${hash(css)}; img-src data:; font-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'`
const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${policy}">
<title>Togle design</title>
<link rel="icon" href="${icon}">
<style>${css}</style>
</head>
<body>
<div id="root"></div>
<script>${js}</script>
</body>
</html>
`
mkdirSync(dirname(target), { recursive: true })
writeFileSync(target, html)
console.log(target, Math.round(Buffer.byteLength(html) / 1024) + ' KB')
