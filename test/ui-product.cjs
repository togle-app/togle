const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { channels } = require('../scripts/channels.cjs')

// An ordinary UI build defaults to stable. For a packaged renderer, check the name against its own build manifest.
function rendererProduct() {
  const entry = process.env.TOGLE_UI_RENDERER
  if (!entry) return channels.stable
  const manifest = path.resolve(path.dirname(entry), '../build-info.json')
  const { appId } = JSON.parse(fs.readFileSync(manifest, 'utf8'))
  const product = Object.values(channels).find(channel => channel.id === appId)
  assert.ok(product, 'the packaged renderer identifies a known Togle app')
  return product
}

module.exports = rendererProduct()
