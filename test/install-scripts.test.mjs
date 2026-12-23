// Install by command: install.ps1 (Windows PowerShell) and install.sh (a POSIX shell with openssl) read the latest release,
// verify the signed manifest and download the listed build for the system. Here they run
// against a stand-in release served on this computer. The cmd.exe test runs a signed fixture that only records its arguments.
import assert from 'node:assert/strict'
import { spawnSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { encodeUpdateManifest, generate, sign, verify, installers, rsaParameters, writeUpdateManifest } from '../scripts/release-key.mjs'

const { key, pub } = generate()
const other = generate()
const files = {
  'Togle.Setup.0.2.0.exe': Buffer.from('a Windows installer, made up'),
  'Togle-0.2.0.AppImage': Buffer.from('a Linux AppImage, made up'),
  'Togle-0.2.0-arm64-mac.zip': Buffer.from('a Mac zip, made up')
}

async function serve(signer = key, builds = files, tag, intercept, options = {}) {
  const releaseTag = tag ?? 'v0.2.0'
  const metadataPath = tag ? 'releases/tags/' + tag : 'release.json'
  const scriptPath = tag ? 'releases/download/' + tag + '/install.ps1' : 'install.ps1'
  const downloads = { ...builds }
  for (const [name, bytes] of Object.entries(builds)) downloads[name + '.sig'] = sign(signer, bytes)
  if (options.includeManifest !== false) {
    const assets = Object.fromEntries(Object.entries(options.signedBuilds ?? builds).map(([name, bytes]) =>
      [name, { sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length }]))
    const manifest = encodeUpdateManifest(options.signedTag ?? releaseTag, assets)
    downloads['togle-update.json'] = manifest
    downloads['togle-update.json.sig'] = sign(signer, manifest)
  }
  const server = http.createServer((req, res) => {
    const name = decodeURIComponent(req.url.slice(1))
    const origin = `http://127.0.0.1:${server.address().port}`
    if (intercept?.(name, req, res)) return
    if (name === scriptPath) {
      res.writeHead(200, { 'Content-Type': 'application/octet-stream' })
      res.end(installers(pub, tag).ps1.replace('https://api.github.com/repos/togle-app/togle', origin))
      return
    }
    if (name === metadataPath) {
      const assets = Object.entries(downloads).map(([file, bytes]) => ({ name: file, size: bytes.length, browser_download_url: origin + '/' + file }))
      res.writeHead(200, { 'Content-Type': 'application/json' }); res.end(JSON.stringify({ tag_name: releaseTag, assets }, null, 2)); return
    }
    if (!Object.hasOwn(downloads, name)) { res.writeHead(404); res.end(); return }
    res.writeHead(200); res.end(downloads[name])
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  const origin = `http://127.0.0.1:${server.address().port}`
  return { origin, url: origin + '/' + metadataPath, close: () => server.close() }
}

const run = (command, args, env, options = {}) => new Promise((resolve, reject) => {
  const child = spawn(command, args, { env: { ...process.env, ...env }, windowsHide: true, ...options })
  let out = ''
  child.stdout.on('data', (chunk) => { out += chunk })
  child.stderr.on('data', (chunk) => { out += chunk })
  child.on('error', reject)
  child.on('close', (code) => resolve({ code, out }))
})

test('the release key signs and checks a file, and the scripts get the key written in', () => {
  const data = Buffer.from('Togle Setup')
  assert.equal(verify(pub, data, sign(key, data)), true)
  assert.equal(verify(pub, Buffer.from('Togle Setup!'), sign(key, data)), false, 'a changed file fails')
  assert.equal(verify(other.pub, data, sign(key, data)), false, 'another key fails')
  const { modulus, exponent } = rsaParameters(pub)
  assert.equal(Buffer.from(modulus, 'base64').length, 384, 'RSA-3072')
  assert.equal(exponent, 'AQAB')
  const { ps1, sh } = installers(pub)
  assert.ok(ps1.includes(modulus) && !ps1.includes('__TOGLE_RELEASE_MODULUS__'))
  assert.ok(sh.includes('-----BEGIN PUBLIC KEY-----') && !sh.includes('__TOGLE_RELEASE_PUBLIC_KEY__'))
  assert.throws(() => installers(key), /use the public release key/i)
  for (const script of [ps1, sh]) assert.ok(script.includes('https://api.github.com/repos/togle-app/togle/releases/latest'))
  const pinned = installers(pub, "beta/test'1")
  for (const script of Object.values(pinned)) {
    assert.ok(script.includes('https://api.github.com/repos/togle-app/togle/releases/tags/beta%2Ftest%271'))
    assert.ok(!script.includes('https://api.github.com/repos/togle-app/togle/releases/latest'))
  }
  assert.match(installers(pub, 'v0.1.0-beta.4').sh, /\[ 'default' = beta \]/)
  assert.match(installers(pub, 'v0.1.0-beta.5').sh, /\[ 'beta' = beta \]/)
})

test('a signed Android beta manifest lists the legacy APK and separate Native ABIs', t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const tag = 'v0.2.0-beta.3'
  const legacy = 'Togle-Android-0.2.0-beta.3.apk'
  const arm = 'Togle-Native-0.2.0-beta.3-arm64-v8a.apk'
  const x86 = 'Togle-Native-0.2.0-beta.3-x86_64.apk'
  const fixture = name => {
    const file = path.join(folder, name)
    const bytes = Buffer.from(`Fixture for ${name}`)
    fs.writeFileSync(file, bytes)
    fs.writeFileSync(file + '.sig', sign(key, bytes))
    return file
  }
  const builds = [legacy, arm, x86].map(fixture)
  writeUpdateManifest(key, tag, folder, builds)
  const manifest = fs.readFileSync(path.join(folder, 'togle-update.json'))
  const signature = fs.readFileSync(path.join(folder, 'togle-update.json.sig'))
  assert.ok(verify(pub, manifest, signature))
  const expected = Object.fromEntries(builds.map(file => {
    const bytes = fs.readFileSync(file)
    return [path.basename(file), { sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length }]
  }))
  assert.deepEqual(JSON.parse(manifest), { schema: 1, tag, assets: expected })
  assert.throws(() => writeUpdateManifest(key, 'v0.2.0-beta.4', folder, [builds[1]]), /does not name an installer/)
  assert.throws(() => writeUpdateManifest(key, 'v0.2.0', folder, [fixture('Togle-Native-0.2.0-arm64-v8a.apk')]), /does not name an installer/)
  assert.throws(() => writeUpdateManifest(key, tag, folder, [fixture('Togle-Native-0.2.0-beta.3-armeabi-v7a.apk')]), /does not name an installer/)
  fs.appendFileSync(builds[2], 'different bytes')
  assert.throws(() => writeUpdateManifest(key, tag, folder, [builds[2]]), /missing a valid release signature/)
})

const powershell = process.platform === 'win32' && spawnSync('powershell.exe', ['-NoProfile', '-Command', '$PSVersionTable.PSVersion.Major'], { windowsHide: true }).status === 0
test('the Windows beta recovers from interrupted downloads and verifies the complete file', { skip: !powershell }, async t => {
  const file = 'Togle.Setup.0.2.0-beta.1.exe', bytes = Buffer.alloc(192 * 1024, 42), cut = 32768
  const systemCurl = fs.existsSync(path.join(process.env.SystemRoot, 'System32', 'curl.exe'))
  for (const acceptsRange of [true, false]) {
    await t.test(acceptsRange ? 'resume' : 'restart when the server ignores Range', async t => {
      const requests = []
      const tag = 'v0.2.0-beta.1'
      const release = await serve(key, { [file]: bytes }, tag, (name, req, res) => {
        if (name !== file) return false
        const range = req.headers.range
        requests.push(range)
        if (requests.length === 1) {
          res.writeHead(200, { 'Content-Length': bytes.length })
          res.write(bytes.subarray(0, cut), () => setTimeout(() => res.destroy(), 60))
        } else if (range && acceptsRange) {
          res.writeHead(206, { 'Content-Range': 'bytes ' + cut + '-' + (bytes.length - 1) + '/' + bytes.length, 'Content-Length': bytes.length - cut })
          res.end(bytes.subarray(cut))
        } else {
          res.writeHead(200, { 'Content-Length': bytes.length }); res.end(bytes)
        }
        return true
      })
      t.after(release.close)
      const url = release.origin + '/releases/download/' + tag + '/install.ps1'
      const result = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', "iex (irm '" + url + "' -ErrorAction Stop)"],
        { TOGLE_INSTALL_RELEASES: release.url, TOGLE_INSTALL_DRY_RUN: '1' })
      assert.equal(result.code, 0, result.out)
      assert.match(result.out, /Signature checked\./)
      assert.ok(requests.length >= 2)
      assert.equal(requests[0], undefined)
      assert.equal(requests[1], systemCurl ? 'bytes=' + cut + '-' : undefined)
    })
  }
})

test('the stable command explains an empty channel and never installs a prerelease', { skip: !powershell }, async t => {
  const release = await serve(key, files, undefined, (name, req, res) => {
    if (name !== 'prerelease') return false
    res.writeHead(200, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify({ tag_name: 'v0.2.0-beta.1', prerelease: true, assets: [] }))
    return true
  })
  t.after(release.close)
  for (const endpoint of ['missing', 'prerelease']) {
    const result = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', "iex (irm '" + release.origin + "/install.ps1' -ErrorAction Stop)"],
      { TOGLE_INSTALL_RELEASES: release.origin + '/' + endpoint, TOGLE_INSTALL_DRY_RUN: '1' })
    assert.notEqual(result.code, 0)
    assert.match(result.out, /No stable Windows release/)
    assert.doesNotMatch(result.out, /Downloading Togle|Signature checked/)
  }
})

async function windowsSetupFixture(t, version = '0.2.0') {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle cmd test '))
  const setup = path.join(folder, 'fixture.exe')
  const marker = path.join(folder, 'arguments.txt')
  t.after(() => {
    for (const file of [setup, marker]) fs.rmSync(file, { force: true })
    fs.rmdirSync(folder)
  })
  const env = { TOGLE_TEST_SETUP: setup, TOGLE_TEST_MARKER: marker, TOGLE_INSTALL_DRY_RUN: '' }
  const fixture = 'public class Setup { public static void Main(string[] args) { System.IO.File.WriteAllLines(System.Environment.GetEnvironmentVariable("TOGLE_TEST_MARKER"), args); } }'
  const compile = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `Add-Type -TypeDefinition '${fixture}' -OutputAssembly $env:TOGLE_TEST_SETUP -OutputType ConsoleApplication -ErrorAction Stop`], env)
  assert.equal(compile.code, 0, compile.out)
  return { env, marker, builds: { [`Togle.Setup.${version}.exe`]: fs.readFileSync(setup) } }
}

test('the GitHub beta command installs its tag when no stable release or website exists', { skip: !powershell && 'needs Windows Command Prompt' }, async (t) => {
  const tag = 'v0.1.0-beta.1'
  const github = 'https://github.com/togle-app/togle'
  const guide = fs.readFileSync(new URL('../docs/releasing.md', import.meta.url), 'utf8')
  const command = guide.split(/\r?\n/).map(line => line.trim()).find(line => line.startsWith('powershell ') && line.includes(github + '/releases/download/' + tag))
  assert.ok(command, 'the Windows command testers get in the release notes')
  const { env, marker, builds } = await windowsSetupFixture(t, tag.slice(1))
  const beta = await serve(key, builds, tag)
  t.after(beta.close)
  const result = await run('cmd.exe', ['/d', '/s', '/c', command.replace(github, beta.origin)],
    { ...env, TOGLE_INSTALL_RELEASES: '' }, { windowsVerbatimArguments: true })
  assert.equal(result.code, 0, result.out)
  assert.ok(result.out.includes('Downloading Togle ' + tag))
  assert.match(result.out, /Signature checked\./)
  assert.match(result.out, /Togle is installed/)
  assert.equal(fs.readFileSync(marker, 'utf8').trim(), '/S')
})

test('the documented Command Prompt command runs a signed setup silently and propagates failures', { skip: !powershell && 'needs Windows Command Prompt' }, async (t) => {
  const { env, marker, builds } = await windowsSetupFixture(t)
  const readme = fs.readFileSync(new URL('../README.md', import.meta.url), 'utf8')
  const stableUrl = 'https://togle.app/stable/install.ps1'
  const command = readme.split(/\r?\n/).find(line => line.startsWith('powershell ') && line.includes(stableUrl))
  assert.ok(command, 'a Command Prompt install command in the user guide')
  const fromCmd = (release, script) => run('cmd.exe', ['/d', '/s', '/c', command.replace(stableUrl, new URL(script, release.url).href)],
    { ...env, TOGLE_INSTALL_RELEASES: release.url }, { windowsVerbatimArguments: true })

  const good = await serve(key, builds)
  t.after(good.close)
  const installed = await fromCmd(good, 'install.ps1')
  assert.equal(installed.code, 0, installed.out)
  assert.match(installed.out, /Togle is installed/)
  assert.equal(fs.readFileSync(marker, 'utf8').trim(), '/S')
  fs.unlinkSync(marker)

  const forged = await serve(other.key, builds)
  t.after(forged.close)
  const rejected = await fromCmd(forged, 'install.ps1')
  assert.notEqual(rejected.code, 0, rejected.out)
  assert.match(rejected.out, /does not match Togle's release key/)
  assert.equal(fs.existsSync(marker), false)
  const missing = await fromCmd(good, 'missing.ps1')
  assert.notEqual(missing.code, 0, missing.out)
  assert.equal(fs.existsSync(marker), false)
})

test('install.ps1 installs only what the release key signed', { skip: !powershell && 'needs Windows PowerShell' }, async () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  const script = path.join(folder, 'install.ps1')
  fs.writeFileSync(script, installers(pub).ps1)
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script]
  const good = await serve()
  try {
    const result = await run('powershell.exe', args, { TOGLE_INSTALL_RELEASES: good.url, TOGLE_INSTALL_DRY_RUN: '1' })
    assert.equal(result.code, 0, result.out)
    assert.match(result.out, /Downloading Togle v0\.2\.0/)
    assert.match(result.out, /Signature checked\./)
    assert.match(result.out, /Checked, not installed: Togle\.Setup\.0\.2\.0\.exe/)
  } finally { good.close() }
  const forged = await serve(other.key)
  try {
    const result = await run('powershell.exe', args, { TOGLE_INSTALL_RELEASES: forged.url, TOGLE_INSTALL_DRY_RUN: '1' })
    assert.notEqual(result.code, 0)
    assert.match(result.out, /does not match Togle's release key, so nothing was installed/)
  } finally { forged.close() }
  // A script published without its key refuses to run.
  fs.copyFileSync(new URL('../install/install.ps1', import.meta.url), script)
  const bare = await run('powershell.exe', args, { TOGLE_INSTALL_RELEASES: 'http://127.0.0.1:9/never' })
  assert.notEqual(bare.code, 0)
  assert.match(bare.out, /no release key written in/)
})

test('the opt-in Native Windows installer authenticates its bundle alongside the Electron installer', {
  skip: !powershell || !['x64', 'arm64'].includes(process.arch)
}, async t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-win-native-'))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const tag = 'v0.2.0-beta.1'
  const architecture = spawnSync('powershell.exe', ['-NoProfile', '-Command',
    '[Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()'],
  { encoding: 'utf8', windowsHide: true })
  assert.equal(architecture.status, 0, architecture.stderr)
  const native = `Togle-Native-${tag.slice(1)}-windows-${architecture.stdout.trim()}-desktop.zip`
  const legacy = `Togle.Setup.${tag.slice(1)}.exe`
  // An empty ZIP reaches the real updater's bundle layout check without running an executable.
  const emptyZip = Buffer.alloc(22)
  emptyZip.writeUInt32LE(0x06054b50)
  const builds = { [native]: emptyZip, [legacy]: files['Togle.Setup.0.2.0.exe'] }
  const script = path.join(folder, 'install.ps1')
  const appData = path.join(folder, 'local')
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script]
  const env = { TEMP: folder, TMP: folder, LOCALAPPDATA: appData, TOGLE_INSTALL_DRY_RUN: '1' }
  async function fromRelease(signer, settings = {}, options = {}) {
    const release = await serve(signer, builds, tag, undefined, options)
    try {
      return await run('powershell.exe', args, { ...env, ...settings, TOGLE_INSTALL_RELEASES: release.url })
    } finally { release.close() }
  }

  fs.writeFileSync(script, installers(pub, tag).ps1)
  const legacyCheck = await fromRelease(key)
  assert.equal(legacyCheck.code, 0, legacyCheck.out)
  assert.ok(legacyCheck.out.includes('Checked, not installed: ' + legacy))
  fs.writeFileSync(script, installers(pub, tag, { nativeWindows: true }).ps1)
  const nativeCheck = await fromRelease(key)
  assert.equal(nativeCheck.code, 0, nativeCheck.out)
  assert.ok(nativeCheck.out.includes('Checked, not installed: ' + native))
  const wrongKey = await fromRelease(other.key, { TOGLE_INSTALL_DRY_RUN: '' })
  assert.notEqual(wrongKey.code, 0, wrongKey.out)
  assert.match(wrongKey.out, /does not match Togle's release key/)
  const changed = await fromRelease(key, { TOGLE_INSTALL_DRY_RUN: '' }, { signedBuilds: { [native]: Buffer.alloc(22, 1) } })
  assert.notEqual(changed.code, 0, changed.out)
  assert.match(changed.out, /installer does not match the signed release/)
  assert.equal(fs.existsSync(appData), false, 'unverified downloads never enter the updater')

  const invalidLayout = await fromRelease(key, { TOGLE_INSTALL_DRY_RUN: '' })
  assert.notEqual(invalidLayout.code, 0, invalidLayout.out)
  assert.match(invalidLayout.out, /signed desktop bundle must contain only the Native client, host and Ghostty library/)
  assert.equal(fs.existsSync(path.join(appData, 'togle-native-preview')), false)
})

const shell = ['sh', 'C:\\Program Files\\Git\\bin\\sh.exe'].find((candidate) => spawnSync(candidate, ['-c', 'command -v openssl && command -v curl'], { windowsHide: true }).status === 0)
test('install.sh installs only what the release key signed', { skip: !shell && 'needs a POSIX shell with curl and openssl' }, async () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  const script = path.join(folder, 'install.sh')
  fs.writeFileSync(script, installers(pub).sh)
  const good = await serve()
  try {
    const linux = await run(shell, [script], { TOGLE_INSTALL_RELEASES: good.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64' })
    assert.equal(linux.code, 0, linux.out)
    assert.match(linux.out, /Signature checked\.\nChecked, not installed: Togle-0\.2\.0\.AppImage/)
    const mac = await run(shell, [script], { TOGLE_INSTALL_RELEASES: good.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'darwin-arm64' })
    assert.match(mac.out, /Checked, not installed: Togle-0\.2\.0-arm64-mac\.zip/)
    const intel = await run(shell, [script], { TOGLE_INSTALL_RELEASES: good.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'darwin-x64' })
    assert.match(intel.out, /has no build for darwin-x64/, 'an Intel Mac never gets the Apple silicon build')
  } finally { good.close() }
  const forged = await serve(other.key)
  try {
    const result = await run(shell, [script], { TOGLE_INSTALL_RELEASES: forged.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64' })
    assert.notEqual(result.code, 0)
    assert.match(result.out, /does not match Togle's release key, so nothing was installed/)
  } finally { forged.close() }
  const host = 'Togle-0.2.0-linux-x64-host.tar.gz'
  const stable = await serve(key, { [host]: Buffer.from('signed production host') })
  try {
    const connector = await run(shell, [script, '--headless'], {
      TOGLE_INSTALL_RELEASES: stable.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64'
    })
    assert.equal(connector.code, 0, connector.out)
    assert.ok(connector.out.includes('Checked, not installed: ' + host))
    const wrong = await run(shell, [script, '--managed-update'], {
      TOGLE_INSTALL_RELEASES: stable.url + '/v0.2.0-beta.1', TOGLE_INSTALL_PLATFORM: 'linux-x64'
    })
    assert.notEqual(wrong.code, 0)
    assert.match(wrong.out, /Choose a specific Togle release to update/)
  } finally { stable.close() }
})

for (const installer of [
  { script: 'ps1', command: powershell && 'powershell.exe', args: file => ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', file] },
  { script: 'sh', command: shell, args: file => [file] }
]) {
  test(`install.${installer.script} requires a signature for the selected version and installer`, { skip: !installer.command }, async t => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-manifest-install-'))
    t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
    const script = path.join(folder, `install.${installer.script}`)
    const changed = Object.fromEntries(Object.entries(files).map(([file, bytes]) => [file, Buffer.alloc(bytes.length, 123)]))
    const cases = [
      { options: { includeManifest: false }, error: /no signed installer manifest/, downloads: false },
      { options: { signedTag: 'v0.1.9' }, error: /signed release version does not match/, downloads: false },
      { options: { signedBuilds: changed }, error: /installer does not match the signed release/, downloads: true },
      { pinned: 'v0.2.1', error: /Expected Togle v0\.2\.1/, downloads: false }
    ]
    for (const { options, pinned, error, downloads } of cases) {
      fs.writeFileSync(script, installers(pub, pinned)[installer.script])
      let requestedBuild = false
      const release = await serve(key, files, undefined, name => { if (Object.hasOwn(files, name)) requestedBuild = true }, options)
      try {
        const result = await run(installer.command, installer.args(script), {
          TOGLE_INSTALL_RELEASES: release.url, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64'
        })
        assert.notEqual(result.code, 0, result.out)
        assert.match(result.out, error)
        assert.equal(requestedBuild, downloads)
      } finally { release.close() }
    }
  })
}

test('the shell installer reports an empty stable channel', { skip: !shell }, async t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  const script = path.join(folder, 'install.sh')
  fs.writeFileSync(script, installers(pub).sh)
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const release = await serve()
  t.after(() => release.close())
  const result = await run(shell, [script], {
    TOGLE_INSTALL_RELEASES: release.origin + '/missing', TOGLE_INSTALL_PLATFORM: 'linux-x64'
  })
  assert.equal(result.code, 1, result.out)
  assert.match(result.out, /No stable release of Togle Free is available yet/)
})

test('the Linux installer retries a partial download and installs Beta alongside Togle', {
  skip: !shell || process.platform !== 'linux'
}, async t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  const script = path.join(folder, 'install.sh')
  const dataHome = path.join(folder, 'user data')
  const tag = 'v0.2.0-beta.1'
  const filename = 'Togle-0.2.0-beta.1.AppImage'
  const bytes = Buffer.from('#!/bin/sh\nprintf "app started\\n"\n')
  let attempts = 0
  const stableApp = path.join(dataHome, 'togle', 'Togle.AppImage')
  const stableShortcut = path.join(dataHome, 'applications', 'togle.desktop')
  for (const file of [stableApp, stableShortcut]) {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, 'existing Togle')
  }
  fs.writeFileSync(script, installers(pub, tag).sh)
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  const release = await serve(key, { 'Togle-0.2.0-beta.1-arm64.AppImage': bytes, [filename]: bytes }, tag, (name, req, res) => {
    if (name !== filename) return false
    if (++attempts !== 1) {
      const start = Number(/^bytes=(\d+)-$/.exec(req.headers.range ?? '')?.[1])
      if (start !== 8) return false
      res.writeHead(206, { 'Content-Length': bytes.length - start, 'Content-Range': `bytes ${start}-${bytes.length - 1}/${bytes.length}` })
      res.end(bytes.subarray(start))
      return true
    }
    res.writeHead(200, { 'Content-Length': bytes.length })
    res.write(bytes.subarray(0, 8), () => setTimeout(() => res.destroy(), 60))
    return true
  })
  t.after(() => release.close())
  const result = await run(shell, [script, '--desktop'], {
    TOGLE_INSTALL_RELEASES: release.url, TOGLE_INSTALL_PLATFORM: 'linux-x64', XDG_DATA_HOME: dataHome, HOME: folder
  })
  assert.equal(result.code, 0, result.out)
  assert.match(result.out, /Togle Beta is installed/)
  assert.equal(attempts, 2)
  assert.deepEqual(fs.readFileSync(path.join(dataHome, 'togle-beta', 'Togle.AppImage')), bytes)
  const launch = path.join(dataHome, 'togle-beta', 'togle-beta')
  assert.ok(fs.readFileSync(path.join(dataHome, 'applications', 'togle-beta.desktop'), 'utf8').includes(`Exec="${launch}"`))
  for (const file of [stableApp, stableShortcut]) assert.equal(fs.readFileSync(file, 'utf8'), 'existing Togle')
  assert.deepEqual(await run(launch, [], {}), { code: 0, out: 'app started\n' })
})

test('the opt-in Native Linux installer verifies a fresh install and upgrade alongside Electron', {
  skip: !shell || process.platform !== 'linux' || !['x64', 'arm64'].includes(process.arch) ||
    spawnSync('cc', ['--version']).status !== 0
}, async t => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-native-install-'))
  t.after(() => fs.rmSync(home, { recursive: true, force: true }))
  const script = path.join(home, 'install-native-linux.sh')
  const dataHome = path.join(home, 'user data')
  const trace = path.join(home, 'native-calls')
  const install = path.join(dataHome, 'togle-native-dev-desktop')
  const launcher = path.join(install, 'togle-native-dev')
  const selected = path.join(install, 'selected')
  const legacy = path.join(dataHome, 'togle-beta', 'Togle.AppImage')
  fs.mkdirSync(path.dirname(legacy), { recursive: true })
  fs.writeFileSync(legacy, 'existing Electron installation')
  const tag = 'v0.2.0-beta.1'
  const nextTag = 'v0.2.0-beta.2'
  const archive = value => `Togle-Native-${value.slice(1)}-linux-${process.arch}-desktop.tar.gz`
  const env = {
    HOME: home, XDG_DATA_HOME: dataHome, TOGLE_INSTALL_PLATFORM: 'linux-' + process.arch,
    TOGLE_TEST_NATIVE_CALLS: trace, TOGLE_NATIVE_DESKTOP_INSTALL: '', TOGLE_INSTALL_DRY_RUN: ''
  }
  function bundle(revision) {
    const dir = path.join(home, revision)
    fs.mkdirSync(dir)
    const host = path.join(dir, 'togle-native-host')
    const result = spawnSync('cc', ['-x', 'c', '-', '-o', host], { input: `
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv) {
  if (argc < 3) return 1;
  FILE *trace = fopen(getenv("TOGLE_TEST_NATIVE_CALLS"), "a");
  if (!trace) return 1;
  fprintf(trace, "${revision}:%s\\n", argv[2]);
  fclose(trace);
  if (argc == 7 && strcmp(argv[2], "verify-update") == 0)
    return getenv("TOGLE_TEST_REJECT_VERIFY") != NULL;
  if (argc == 3 && strcmp(argv[2], "store-format") == 0) {
    puts("1");
    return 0;
  }
  return 1;
}
` })
    assert.equal(result.status, 0, result.stderr?.toString())
    for (const name of ['togle-native-terminal', 'libghostty-vt.so']) fs.copyFileSync(host, path.join(dir, name))
    const tar = spawnSync('tar', ['-czf', '-', '-C', dir, 'togle-native-host', 'togle-native-terminal', 'libghostty-vt.so'])
    assert.equal(tar.status, 0, tar.stderr?.toString())
    return tar.stdout
  }
  const first = bundle('first')
  const second = bundle('second')
  fs.writeFileSync(script, installers(pub, tag, { nativeLinux: true }).sh)
  async function fromRelease(signer, releaseTag, data, { intercept, signedBuilds, ...settings } = {}) {
    const release = await serve(signer, data, releaseTag, intercept, { signedBuilds })
    try {
      return await run(shell, ['-c', 'cat "$TOGLE_TEST_INSTALL_SCRIPT" | sh'], {
        ...env, ...settings, TOGLE_TEST_INSTALL_SCRIPT: script, TOGLE_INSTALL_RELEASES: release.url
      })
    } finally { release.close() }
  }
  const builds = { [archive(tag)]: first, 'Togle-0.2.0-beta.1.AppImage': files['Togle-0.2.0.AppImage'] }
  const legacyScript = path.join(home, 'install.sh')
  fs.writeFileSync(legacyScript, installers(pub, tag).sh)
  const legacyRelease = await serve(key, builds, tag)
  try {
    const legacyDryRun = await run(shell, [legacyScript, '--desktop'], {
      ...env, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_RELEASES: legacyRelease.url
    })
    assert.equal(legacyDryRun.code, 0, legacyDryRun.out)
    assert.match(legacyDryRun.out, /Checked, not installed: Togle-0\.2\.0-beta\.1\.AppImage/)
  } finally { legacyRelease.close() }
  const dryRun = await fromRelease(key, tag, builds, { TOGLE_INSTALL_DRY_RUN: '1' })
  assert.equal(dryRun.code, 0, dryRun.out)
  assert.ok(dryRun.out.includes('Checked, not installed: ' + archive(tag)))
  const wrongKey = await fromRelease(other.key, tag, builds)
  assert.notEqual(wrongKey.code, 0, wrongKey.out)
  assert.match(wrongKey.out, /does not match Togle's release key/)
  const changed = await fromRelease(key, tag, builds, { signedBuilds: { [archive(tag)]: second } })
  assert.notEqual(changed.code, 0, changed.out)
  assert.match(changed.out, /does not match the signed release/)
  const detached = await fromRelease(key, tag, builds, { intercept(name, req, res) {
    if (name !== archive(tag) + '.sig') return false
    res.end(sign(other.key, first))
    return true
  } })
  assert.notEqual(detached.code, 0, detached.out)
  assert.match(detached.out, /bundle signature did not verify/)
  assert.equal(fs.existsSync(trace), false, 'no unverified candidate may execute')

  const incompatible = await fromRelease(key, tag, builds, { TOGLE_TEST_REJECT_VERIFY: '1' })
  assert.notEqual(incompatible.code, 0, incompatible.out)
  assert.match(incompatible.out, /host could not verify the signed release/)
  assert.equal(fs.existsSync(launcher), false)
  assert.equal(fs.existsSync(selected), false)
  assert.equal(fs.readFileSync(trace, 'utf8'), 'first:verify-update\n')
  fs.unlinkSync(trace)

  const installed = await fromRelease(key, tag, builds)
  assert.equal(installed.code, 0, installed.out)
  assert.ok(installed.out.includes('Open it with "' + launcher + '"'))
  const shortcut = fs.readFileSync(path.join(dataHome, 'applications', 'app.togle.native.dev.desktop'), 'utf8').split('\n')
  assert.ok(shortcut.includes(`Exec="${launcher}"`))
  const icon = path.join(install, 'togle.svg')
  assert.ok(shortcut.includes('Icon=' + icon))
  assert.equal(fs.readFileSync(icon, 'utf8').trim(),
    fs.readFileSync(new URL('../build/icon.svg', import.meta.url), 'utf8').replace(/\r\n/g, '\n').trim())
  assert.equal(fs.readFileSync(trace, 'utf8'), 'first:verify-update\nfirst:store-format\n')
  const firstRevision = fs.readFileSync(selected, 'utf8').trim()
  fs.unlinkSync(trace)

  fs.writeFileSync(script, installers(pub, nextTag, { nativeLinux: true }).sh)
  const nextBuilds = { [archive(nextTag)]: second }
  const refusedUpgrade = await fromRelease(key, nextTag, nextBuilds, { TOGLE_TEST_REJECT_VERIFY: '1' })
  assert.notEqual(refusedUpgrade.code, 0, refusedUpgrade.out)
  assert.match(refusedUpgrade.out, /Signature verification failed/)
  assert.equal(fs.readFileSync(trace, 'utf8'), 'first:verify-update\n')
  assert.equal(fs.readFileSync(selected, 'utf8').trim(), firstRevision)
  fs.unlinkSync(trace)

  const upgraded = await fromRelease(key, nextTag, nextBuilds)
  assert.equal(upgraded.code, 0, upgraded.out)
  assert.equal(fs.readFileSync(trace, 'utf8'), 'first:verify-update\nsecond:verify-update\nsecond:store-format\n')
  const [current, previous] = fs.readFileSync(selected, 'utf8').trim().split(' ')
  assert.notEqual(current, firstRevision)
  assert.equal(previous, firstRevision)
  const rollback = await run(shell, [launcher, '--rollback'], env)
  assert.equal(rollback.code, 0, rollback.out)
  assert.equal(fs.readFileSync(selected, 'utf8').trim(), firstRevision + ' ' + current)
  assert.equal(fs.readFileSync(legacy, 'utf8'), 'existing Electron installation')
})

test('the opt-in Native Linux host bootstraps and rolls back its own signed service', {
  skip: !shell || process.platform !== 'linux' || !['x64', 'arm64'].includes(process.arch) ||
    spawnSync('cc', ['--version']).status !== 0
}, async t => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-native-host-install-'))
  t.after(() => fs.rmSync(home, { recursive: true, force: true }))
  const script = path.join(home, 'install-native-linux-host.sh')
  const bin = path.join(home, 'bin')
  const data = path.join(home, 'data')
  const state = path.join(home, 'state')
  const config = path.join(home, 'config')
  const runtime = path.join(home, 'runtime')
  const instance = 'togle-native-dev-preview-beta'
  const workspace = path.join(state, instance)
  const installation = path.join(data, instance)
  const active = path.join(installation, 'fixture-active')
  const calls = path.join(home, 'verifier-calls')
  const legacy = path.join(state, 'togle-beta', 'host')
  fs.mkdirSync(legacy, { recursive: true })
  fs.writeFileSync(path.join(legacy, 'keep'), 'legacy host state')
  fs.mkdirSync(bin)
  fs.mkdirSync(runtime)
  fs.writeFileSync(path.join(bin, 'systemctl'), `#!/bin/sh
[ "$1" = --user ] || exit 2
command=$2
shift 2
for unit do :; done
[ "$command" != daemon-reload ] || exit 0
service="$XDG_CONFIG_HOME/systemd/user/$unit"
active="$XDG_DATA_HOME/\${unit%-host.service}/fixture-active"
case "$command" in
  is-active) [ -s "$active" ] ;;
  is-failed) exit 1 ;;
  start)
    revision=$(sed -n '/^Environment="TOGLE_NATIVE_HOST_REVISION=/ { s/^Environment="TOGLE_NATIVE_HOST_REVISION=//; s/"$//; p; }' "$service")
    [ "\${#revision}" -eq 64 ] && printf '%s\\n' "$revision" > "$active" ;;
  stop) rm -f "$active" ;;
  *) exit 2 ;;
esac
`, { mode: 0o755 })
  const env = {
    HOME: home, XDG_DATA_HOME: data, XDG_CONFIG_HOME: config, XDG_STATE_HOME: state, XDG_RUNTIME_DIR: runtime,
    PATH: bin + ':' + process.env.PATH, TOGLE_NATIVE_DEPLOY_INSTANCE: 'unused', TOGLE_INSTALL_DRY_RUN: '',
    TOGLE_INSTALL_PLATFORM: 'linux-' + process.arch, TOGLE_TEST_NATIVE_CALLS: calls,
    TOGLE_TEST_NATIVE_ACTIVE: active, TOGLE_TEST_NATIVE_GATE: path.join(installation, 'validating')
  }
  function archive(revision) {
    const directory = path.join(home, revision)
    fs.mkdirSync(directory)
    const host = path.join(directory, 'togle-native-host')
    const compiled = spawnSync('cc', ['-x', 'c', '-', '-o', host], { input: `
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
int main(int argc, char **argv) {
  if (argc < 3) return 1;
  if (!strcmp(argv[2], "verify-update") && argc == 7) {
    FILE *calls = fopen(getenv("TOGLE_TEST_NATIVE_CALLS"), "a");
    if (!calls) return 1;
    fputs("${revision}\\n", calls);
    fclose(calls);
    const char *reject = getenv("TOGLE_TEST_REJECT_VERIFY");
    return reject && !strcmp(reject, "${revision}");
  }
  if (!strcmp(argv[2], "store-format")) { puts("1"); return 0; }
  if (!strcmp(argv[2], "shutdown")) {
    if (getenv("TOGLE_TEST_NATIVE_BUSY")) { puts("Host has active sessions"); return 1; }
    return unlink(getenv("TOGLE_TEST_NATIVE_ACTIVE"));
  }
  if (!strcmp(argv[2], "status")) {
    FILE *active = fopen(getenv("TOGLE_TEST_NATIVE_ACTIVE"), "r");
    if (!active) return 1;
    char revision[65];
    int result = fscanf(active, "%64s", revision);
    fclose(active);
    if (result != 1) return 1;
    printf("{\\"revision\\":\\"%s\\",\\"staged\\":%s}\\n", revision,
      access(getenv("TOGLE_TEST_NATIVE_GATE"), F_OK) == 0 ? "true" : "false");
    return 0;
  }
  return 1;
}
` })
    assert.equal(compiled.status, 0, compiled.stderr.toString())
    fs.copyFileSync(host, path.join(directory, 'libghostty-vt.so'))
    const bundle = spawnSync('tar', ['-czf', '-', '-C', directory, 'togle-native-host', 'libghostty-vt.so'])
    assert.equal(bundle.status, 0, bundle.stderr.toString())
    return bundle.stdout
  }
  const firstTag = 'v0.2.0-beta.3'
  const nextTag = 'v0.2.0-beta.4'
  const firstBundle = archive('first')
  const secondBundle = archive('second')
  const firstName = `Togle-Native-${firstTag.slice(1)}-linux-${process.arch}-host.tar.gz`
  const nextName = `Togle-Native-${nextTag.slice(1)}-linux-${process.arch}-host.tar.gz`
  const first = await serve(key, { [firstName]: firstBundle }, firstTag)
  t.after(first.close)
  const next = await serve(key, { [nextName]: secondBundle }, nextTag)
  t.after(next.close)
  const badSignature = await serve(key, { [firstName]: firstBundle }, firstTag, (name, req, res) => {
    if (name !== firstName + '.sig') return false
    res.end(sign(other.key, firstBundle))
    return true
  })
  t.after(badSignature.close)
  const command = (release, settings = {}, flags = []) => run(shell, [script, ...flags],
    { ...env, TOGLE_INSTALL_RELEASES: release.url, ...settings })
  fs.writeFileSync(script, installers(pub, firstTag, { nativeLinuxHost: true }).sh)

  const rejected = await command(badSignature)
  assert.notEqual(rejected.code, 0, rejected.out)
  assert.match(rejected.out, /bundle signature did not verify/)
  assert.equal(fs.existsSync(calls), false, 'an unverified archive must not run')
  fs.mkdirSync(workspace, { recursive: true })
  const occupied = path.join(workspace, 'keep')
  fs.writeFileSync(occupied, 'existing preview workspace')
  const refused = await command(first)
  assert.notEqual(refused.code, 0, refused.out)
  assert.match(refused.out, /empty workspace/)
  assert.equal(fs.readFileSync(occupied, 'utf8'), 'existing preview workspace')
  fs.unlinkSync(occupied)
  const initial = await command(first)
  assert.equal(initial.code, 0, initial.out)
  assert.equal(fs.readFileSync(calls, 'utf8'), 'first\n')
  const firstRevision = fs.readFileSync(active, 'utf8')
  assert.match(firstRevision, /^[a-f0-9]{64}\n$/)
  fs.writeFileSync(occupied, 'keep across the signed upgrade')

  fs.writeFileSync(script, installers(pub, nextTag, { nativeLinuxHost: true }).sh)
  fs.unlinkSync(calls)
  const oldVerifier = await command(next, { TOGLE_TEST_REJECT_VERIFY: 'first' })
  assert.notEqual(oldVerifier.code, 0, oldVerifier.out)
  assert.match(oldVerifier.out, /installed Native Host/)
  assert.equal(fs.readFileSync(calls, 'utf8'), 'first\n')
  assert.equal(fs.readFileSync(active, 'utf8'), firstRevision)

  fs.unlinkSync(calls)
  const deferred = await command(next, { TOGLE_TEST_NATIVE_BUSY: '1' })
  assert.notEqual(deferred.code, 0, deferred.out)
  assert.match(deferred.out, /Host has active sessions/)
  assert.equal(fs.readFileSync(calls, 'utf8'), 'first\nsecond\n')
  assert.equal(fs.readFileSync(active, 'utf8'), firstRevision)
  const upgraded = await command(next, {}, ['--wait'])
  assert.equal(upgraded.code, 0, upgraded.out)
  assert.notEqual(fs.readFileSync(active, 'utf8'), firstRevision)
  const offline = { url: 'http://127.0.0.1:1' }
  const rollback = await command(offline, {}, ['--rollback'])
  assert.equal(rollback.code, 0, rollback.out)
  assert.equal(fs.readFileSync(active, 'utf8'), firstRevision)
  const status = await command(offline, {}, ['--status'])
  assert.equal(status.code, 0, status.out)
  assert.ok(status.out.includes(firstRevision.trim()))
  fs.writeFileSync(script, installers(pub, 'v0.2.0', { nativeLinuxHost: true }).sh)
  const stable = await command(offline, {}, ['--status'])
  assert.equal(stable.code, 0, stable.out)
  assert.match(stable.out, /Native Dev is stopped/)
  assert.equal(fs.readFileSync(occupied, 'utf8'), 'keep across the signed upgrade')
  assert.equal(fs.readFileSync(path.join(legacy, 'keep'), 'utf8'), 'legacy host state')
})

for (const beta of [true, false]) test(`the Linux ${beta ? 'Beta' : 'stable'} installer starts a signed host and offers to pair in a terminal`, {
  skip: !shell || process.platform !== 'linux'
}, async t => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-host-install-'))
  t.after(() => fs.rmSync(home, { recursive: true, force: true }))
  const tag = beta ? 'v0.2.0-beta.1' : 'v0.2.0'
  const binary = beta ? 'togle-beta' : 'togle'
  const flags = beta ? [] : ['--headless']
  const script = path.join(home, 'install.sh')
  fs.writeFileSync(script, installers(pub, tag).sh)
  const staging = path.join(home, 'togle')
  fs.mkdirSync(staging)
  fs.writeFileSync(path.join(staging, 'node'), '#!/bin/sh\nexit 0\n', { mode: 0o755 })
  fs.writeFileSync(path.join(staging, binary), [
    '#!/bin/sh',
    'printf "%s\\n" "${1:-setup}" >> "$HOME/calls"',
    'if [ "${TOGLE_TEST_UNKNOWN_HOST:-}" = 1 ] && [ "${1:-}" = status ]; then echo "Togle is running."; fi',
    'if [ "$#" = 0 ]; then echo "https://togle.app/connect/#1234-ABCD"; fi',
    'if [ "$#" = 0 ] && [ -t 0 ]; then echo "Setup can read the terminal."; fi',
    '',
  ].join('\n'), { mode: 0o755 })
  const tar = spawnSync('tar', ['-czf', '-', '-C', home, 'togle'])
  assert.equal(tar.status, 0, tar.stderr.toString())
  const desktop = { 'Togle-0.2.0-beta.1.AppImage': Buffer.from('desktop') }
  const file = `Togle-${tag.slice(1)}-linux-x64-host.tar.gz`
  const missing = await serve(key, desktop, tag)
  t.after(() => missing.close())
  const tampered = await serve(other.key, { ...desktop, [file]: tar.stdout }, tag)
  t.after(() => tampered.close())
  const signed = await serve(key, { ...desktop, [file]: tar.stdout }, tag)
  t.after(() => signed.close())
  const env = {
    HOME: home, XDG_DATA_HOME: path.join(home, 'user data'),
    TOGLE_INSTALL_PLATFORM: 'linux-x64', DISPLAY: '', WAYLAND_DISPLAY: ''
  }
  const command = (url) => run(shell, [script, ...flags], { ...env, TOGLE_INSTALL_RELEASES: url })
  const unavailable = await command(missing.url)
  assert.equal(unavailable.code, 1)
  assert.match(unavailable.out, /no signed terminal build/)
  const refused = await command(tampered.url)
  assert.equal(refused.code, 1)
  assert.match(refused.out, /does not match Togle's release key/)
  assert.ok(!fs.existsSync(path.join(home, 'calls')))
  const installed = await command(signed.url)
  assert.equal(installed.code, 0, installed.out)
  assert.match(installed.out, /installed and running/)
  assert.match(installed.out, /setup in your terminal to continue/)
  assert.doesNotMatch(installed.out, /connect\/#/)
  assert.doesNotMatch(installed.out, /applications menu/)
  assert.equal(fs.readFileSync(path.join(home, 'calls'), 'utf8'), 'status\nstart\n')
  const launcher = path.join(home, '.local/bin', binary)
  assert.equal((await run(launcher, ['status'], env)).code, 0)
  const current = fs.readlinkSync(launcher)
  const blocked = await run(shell, [script, ...flags], { ...env, TOGLE_INSTALL_RELEASES: signed.url, TOGLE_TEST_UNKNOWN_HOST: '1' })
  assert.equal(blocked.code, 1)
  assert.match(blocked.out, /Could not identify the running Togle service/)
  assert.equal(fs.readlinkSync(launcher), current)
  assert.doesNotMatch(fs.readFileSync(path.join(home, 'calls'), 'utf8'), /shutdown/)

  const interactive = await run('script', ['-qefc', 'cat "$TOGLE_TEST_INSTALL_SCRIPT" | sh -s -- ' + flags.join(' '), '/dev/null'], {
    ...env, TOGLE_INSTALL_RELEASES: signed.url, TOGLE_TEST_INSTALL_SCRIPT: script
  })
  assert.equal(interactive.code, 0, interactive.out)
  assert.match(interactive.out, /Setup can read the terminal\./)
  assert.match(interactive.out, /https:\/\/togle\.app\/connect\/#1234-ABCD/)
})

test('the Mac installer verifies the staged app before replacing the existing installation', {
  skip: !shell || process.platform === 'win32'
}, async t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-install-'))
  const script = path.join(folder, 'install.sh')
  const app = path.join(folder, 'Applications', 'Togle.app')
  const commands = path.join(folder, 'bin')
  fs.mkdirSync(app, { recursive: true })
  fs.mkdirSync(commands)
  fs.writeFileSync(path.join(app, 'version.txt'), 'previous')
  fs.writeFileSync(script, installers(pub).sh)
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))

  // Stand-ins exercise the installer's replacement logic on the Linux test runner.
  fs.writeFileSync(path.join(commands, 'ditto'), '#!/bin/sh\nmkdir "$4/Togle.app"\nprintf "new" > "$4/Togle.app/version.txt"\n', { mode: 0o755 })
  fs.writeFileSync(path.join(commands, 'syspolicy_check'), '#!/bin/sh\nexit "$QA_GATEKEEPER_STATUS"\n', { mode: 0o755 })
  fs.writeFileSync(path.join(commands, 'pgrep'), '#!/bin/sh\nexit 1\n', { mode: 0o755 })
  const release = await serve()
  t.after(() => release.close())
  const env = {
    HOME: folder, PATH: commands + path.delimiter + process.env.PATH,
    TOGLE_INSTALL_RELEASES: release.url, TOGLE_INSTALL_PLATFORM: 'darwin-arm64'
  }
  const rejected = await run(shell, [script], { ...env, QA_GATEKEEPER_STATUS: '1' })
  assert.equal(rejected.code, 1, rejected.out)
  assert.match(rejected.out, /macOS could not verify the Togle Free app/)
  assert.equal(fs.readFileSync(path.join(app, 'version.txt'), 'utf8'), 'previous')

  const installed = await run(shell, [script], { ...env, QA_GATEKEEPER_STATUS: '0' })
  assert.equal(installed.code, 0, installed.out)
  assert.equal(fs.readFileSync(path.join(app, 'version.txt'), 'utf8'), 'new')
  assert.deepEqual(fs.readdirSync(path.dirname(app)), ['Togle.app'])
})
