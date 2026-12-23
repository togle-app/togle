const { app, safeStorage } = require('electron')
const assert = require('node:assert/strict')
const fs = require('node:fs/promises')
const path = require('node:path')

async function readCopy(source, filename, destination, product, extra) {
  assert(source && destination && !extra.length &&
    ['Togle Dev', 'Togle Beta', 'Togle'].includes(product) &&
    path.isAbsolute(source) && path.basename(source) === filename &&
    path.isAbsolute(destination),
  `Pass the copied ${filename}, a new absolute JSON path and the original Togle app name.`)
  return decryptCopy(source, filename, product)
}

// A private pipe can deliver a reviewed projection without a plaintext export.
async function decryptCopy(source, filename, product) {
  assert(source && path.isAbsolute(source) && path.basename(source) === filename &&
    ['Togle Dev', 'Togle Beta', 'Togle'].includes(product), 'Choose a copied Togle data file.')
  app.setName(product)
  app.setPath('userData', path.dirname(source))
  await app.whenReady()
  const info = await fs.stat(source)
  assert(info.isFile() && info.size <= 16 * 1024 * 1024, 'Choose a copied Togle data file.')
  try {
    return JSON.parse(safeStorage.decryptString(await fs.readFile(source)))
  } catch {
    throw new Error("Use the original OS user and app name. Keep the original installation's Local State file with the copy when present.")
  }
}

async function writeCopy(destination, copy) {
  const stage = await fs.mkdtemp(path.join(path.dirname(destination), '.togle-export-'))
  const pending = path.join(stage, 'copy.json')
  try {
    await fs.writeFile(pending, JSON.stringify(copy, null, 2) + '\n', { mode: 0o600, flag: 'wx' })
    await fs.link(pending, destination)
  } finally {
    await fs.rm(pending, { force: true })
    await fs.rmdir(stage)
  }
}

module.exports = { readCopy, writeCopy, decryptCopy }
