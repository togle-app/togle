const assert = require('node:assert/strict')
const { spawnSync } = require('node:child_process')
const { createDecipheriv, pbkdf2Sync } = require('node:crypto')
const fs = require('node:fs/promises')
const path = require('node:path')

const products = ['Togle Dev', 'Togle Beta', 'Togle']

async function readCopy(source, filename, destination, product, extra) {
  assert(source && destination && !extra.length &&
    products.includes(product) &&
    path.isAbsolute(source) && path.basename(source) === filename &&
    path.isAbsolute(destination),
  `Pass the copied ${filename}, a new absolute JSON path and the original Togle app name.`)
  return decryptCopy(source, filename, product)
}

// A private pipe can deliver a reviewed projection without a plaintext export.
async function decryptCopy(source, filename, product) {
  assert(source && path.isAbsolute(source) && path.basename(source) === filename &&
    products.includes(product), 'Choose a copied Togle data file.')
  const info = await fs.stat(source)
  assert(info.isFile() && info.size <= 16 * 1024 * 1024, 'Choose a copied Togle data file.')
  try {
    const sealed = await fs.readFile(source)
    return JSON.parse(open(sealed, await savedKey(path.dirname(source), product, sealed)))
  } catch {
    throw new Error("Use the original OS user and app name. Keep the original installation's Local State file with the copy when present.")
  }
}

// The keys pass through pipes only. They never appear in arguments or in the output.
function ask(program, args, input = '') {
  const child = spawnSync(program, args, { input, encoding: 'utf8', timeout: 60_000, windowsHide: true })
  assert(child.status === 0 && child.stdout)
  return child.stdout.replace(/\r?\n$/, '')
}

// The earlier desktop kept one key for all its files under the guard of the operating system.
async function savedKey(folder, product, sealed) {
  if (process.platform === 'win32') {
    const state = JSON.parse(await fs.readFile(path.join(folder, 'Local State'), 'utf8'))
    const key = Buffer.from(state.os_crypt.encrypted_key, 'base64')
    assert(key.subarray(0, 5).toString() === 'DPAPI')
    const powershell = path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe')
    const unprotect = `$ErrorActionPreference = 'Stop'
      $null = [Reflection.Assembly]::LoadWithPartialName('System.Security')
      $sealed = [Convert]::FromBase64String([Console]::In.ReadToEnd())
      [Convert]::ToBase64String([Security.Cryptography.ProtectedData]::Unprotect($sealed, $null, 'CurrentUser'))`
    return Buffer.from(ask(powershell, ['-NoProfile', '-NonInteractive', '-Command', unprotect],
      key.subarray(5).toString('base64')), 'base64')
  }
  // Unchecked: the tests cover the format, but nobody has opened a real copy on macOS or Linux yet.
  if (process.platform === 'darwin') return ask('security', ['find-generic-password', '-w', '-s', product + ' Safe Storage'])
  const keyring = sealed.subarray(0, 3).toString() === 'v11'
  return keyring ? ask('secret-tool', ['lookup', 'application', product]) : 'peanuts'
}

function open(sealed, key, platform = process.platform) {
  const format = sealed.subarray(0, 3).toString()
  const body = sealed.subarray(3)
  assert(format === 'v10' || (format === 'v11' && platform === 'linux'))
  if (platform === 'win32') {
    const cipher = createDecipheriv('aes-256-gcm', key, body.subarray(0, 12))
    cipher.setAuthTag(body.subarray(-16))
    return Buffer.concat([cipher.update(body.subarray(12, -16)), cipher.final()]).toString()
  }
  const derived = pbkdf2Sync(key, 'saltysalt', platform === 'darwin' ? 1003 : 1, 16, 'sha1')
  const cipher = createDecipheriv('aes-128-cbc', derived, Buffer.alloc(16, ' '))
  return Buffer.concat([cipher.update(body), cipher.final()]).toString()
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

module.exports = { readCopy, writeCopy, decryptCopy, open }
