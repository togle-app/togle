// Install by command: install-native-windows.ps1 (Windows PowerShell), install-native-linux.sh and
// install-native-linux-host.sh (a POSIX shell with openssl) read a release, verify the signed manifest and download
// the listed package for the system. Here they run against a stand-in release served on this computer.
import assert from 'node:assert/strict'
import { spawnSync, spawn } from 'node:child_process'
import { createHash, createPublicKey } from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  encodeUpdateManifest, generate, installScript, pinnedReleaseKey, rsaParameters, sign, verify, writeUpdateManifest
} from '../scripts/release-key.mjs'

const { key, pub } = generate()
const other = generate()
const repository = (file) => fileURLToPath(new URL('../' + file, import.meta.url))
const github = 'https://api.github.com/repos/togle-app/togle'

// Windows PowerShell installs the package for the architecture that it reports.
const windows = process.platform === 'win32' ? spawnSync('powershell.exe', ['-NoProfile', '-Command',
  '[Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()'],
{ encoding: 'utf8', windowsHide: true }).stdout?.trim() : ''
const powershell = ['x64', 'arm64'].includes(windows) && 'powershell.exe'
const shell = ['sh', 'C:\\Program Files\\Git\\bin\\sh.exe'].find((candidate) => spawnSync(candidate, ['-c', 'command -v openssl && command -v curl'], { windowsHide: true }).status === 0)

const shellRefusals = {
  'a system without a build': { env: { TOGLE_INSTALL_PLATFORM: 'darwin-arm64' }, error: /has no (desktop|host) build for darwin-arm64/ },
  'an architecture that the release leaves out': { env: { TOGLE_INSTALL_PLATFORM: 'linux-arm64' }, error: /has no signed build for linux-arm64/ },
  'a package signature from another key': {
    release: {
      intercept(name, req, res) {
        if (!name.endsWith('.tar.gz.sig')) return false
        res.end(sign(other.key, bundles('v0.2.0')[name.slice(0, -4)]))
        return true
      }
    },
    error: /bundle signature did not verify/, downloads: true
  }
}
const installers = [{
  command: 'native-windows-installer', source: 'install/install.ps1', program: powershell,
  args: (file) => ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', file],
  bundle: (version) => `Togle-Native-${version}-windows-${windows || 'x64'}-desktop.zip`
}, {
  command: 'native-linux-installer', source: 'install/install.sh', program: shell, args: (file) => [file],
  bundle: (version) => `Togle-Native-${version}-linux-x64-desktop.tar.gz`,
  refusals: { ...shellRefusals, 'an option': { flags: ['--status'], error: /takes no options/ } }
}, {
  command: 'native-linux-host-installer', source: 'install/install.sh', program: shell, args: (file) => [file],
  bundle: (version) => `Togle-Native-${version}-linux-x64-host.tar.gz`,
  refusals: { ...shellRefusals, 'an unknown option': { flags: ['--headless'], error: /Use --wait, --status, --rollback or --recover/ } }
}].map((installer) => ({ ...installer, file: installScript(installer.command, pub).file }))

const bundles = (tag) => Object.fromEntries(installers.map(({ bundle }) => bundle(tag.slice(1))).map((name) => [name, Buffer.from(`${name}, made up`)]))

/** A stand-in for GitHub with one release: its listing, its packages, their signatures and the install scripts for its tag. */
async function serve(t, { signer = key, tag = 'v0.2.0', builds = bundles(tag), intercept, draft = false, manifest = true, signedTag = tag, signedBuilds = builds } = {}) {
  const downloads = { ...builds }
  for (const [name, bytes] of Object.entries(builds)) downloads[name + '.sig'] = sign(signer, bytes)
  if (manifest) {
    const details = encodeUpdateManifest(signedTag, Object.fromEntries(Object.entries(signedBuilds).map(([name, bytes]) =>
      [name, { sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length }])))
    downloads['togle-update.json'] = details
    downloads['togle-update.json.sig'] = sign(signer, details)
  }
  const requests = []
  const server = http.createServer((req, res) => {
    const name = decodeURIComponent(req.url.slice(1))
    requests.push(name)
    if (intercept?.(name, req, res)) return
    if (name === 'releases/latest' || name === 'releases/tags/' + tag) {
      const assets = Object.entries(downloads).map(([file, bytes]) => ({ name: file, size: bytes.length, browser_download_url: origin + '/' + file }))
      res.writeHead(200, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ tag_name: tag, draft, prerelease: tag.includes('-beta.'), assets }, null, 2))
      return
    }
    if (!Object.hasOwn(downloads, name)) { res.writeHead(404); res.end(); return }
    res.writeHead(200); res.end(downloads[name])
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  t.after(() => server.close())
  const origin = `http://127.0.0.1:${server.address().port}`
  for (const { command, file } of installers) downloads[file] = Buffer.from(installScript(command, pub, tag).text.replace(github, origin))
  return { origin, requests, url: origin + '/releases/tags/' + tag }
}

const run = (command, args, env, options = {}) => new Promise((resolve, reject) => {
  const child = spawn(command, args, { env: { ...process.env, ...env }, windowsHide: true, ...options })
  let out = ''
  child.stdout.on('data', (chunk) => { out += chunk })
  child.stderr.on('data', (chunk) => { out += chunk })
  child.on('error', reject)
  child.on('close', (code) => resolve({ code, out }))
})

function scratch(t, name = 'togle-install-') {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), name))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  return folder
}

/** Runs an install script from a file. It checks the download and installs nothing. */
function dryRun(t, installer, address, { tag, env, flags = [] } = {}) {
  const script = path.join(scratch(t), installer.file)
  fs.writeFileSync(script, installScript(installer.command, pub, tag).text)
  return run(installer.program, [...installer.args(script), ...flags], {
    TOGLE_INSTALL_RELEASES: address, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64', ...env
  })
}

test('the release key signs and checks a file, and the scripts get the key written in', () => {
  const data = Buffer.from('Togle package')
  assert.equal(verify(pub, data, sign(key, data)), true)
  assert.equal(verify(pub, Buffer.from('Togle package!'), sign(key, data)), false, 'a changed file fails')
  assert.equal(verify(other.pub, data, sign(key, data)), false, 'another key fails')
  const { modulus, exponent } = rsaParameters(pub)
  assert.equal(Buffer.from(modulus, 'base64').length, 384, 'RSA-3072')
  assert.equal(exponent, 'AQAB')
  for (const { command, file } of installers) {
    const { text } = installScript(command, pub)
    assert.ok(text.includes(pub.trim()), file)
    assert.equal(text.includes(modulus), file.endsWith('.ps1'), file)
    assert.doesNotMatch(text, /__TOGLE_RELEASE_/, file)
    assert.ok(text.includes(github + '/releases/latest'), file)
    const pinned = installScript(command, pub, "beta/test'1").text
    assert.ok(pinned.includes(github + '/releases/tags/beta%2Ftest%271'), file)
    assert.ok(!pinned.includes(github + '/releases/latest'), file)
    assert.throws(() => installScript(command, key), /use the public release key/i)
    assert.throws(() => installScript(command, pub, ' '), /release tag must have a name/)
  }
})

test('the app, the Windows updater and the release tool share one pinned RSA-3072 key', () => {
  assert.equal(fs.readFileSync(repository('native/release-key.pub'), 'utf8').match(/BEGIN PUBLIC KEY/g).length, 1)
  const pinned = createPublicKey(pinnedReleaseKey())
  assert.equal(pinned.asymmetricKeyType, 'rsa')
  assert.equal(pinned.asymmetricKeyDetails.modulusLength, 3072)
})

test('the signed manifest lists the packages of one release', (t) => {
  const folder = scratch(t)
  const tag = 'v0.2.0-beta.3'
  const fixture = (name) => {
    const file = path.join(folder, name)
    const bytes = Buffer.from(`Fixture for ${name}`)
    fs.writeFileSync(file, bytes)
    fs.writeFileSync(file + '.sig', sign(key, bytes))
    return file
  }
  const names = (version) => ['x64', 'arm64'].flatMap((architecture) => [
    `Togle-Native-${version}-linux-${architecture}-desktop.tar.gz`, `Togle-Native-${version}-linux-${architecture}-host.tar.gz`,
    `Togle-Native-${version}-windows-${architecture}-desktop.zip`, `Togle-Native-${version}-windows-${architecture}-host.zip`,
    `Togle-Native-${version}-${architecture}-mac.zip`
  ])
  const phones = ['Togle-Native-0.2.0-beta.3-arm64-v8a.apk', 'Togle-Native-0.2.0-beta.3-x86_64.apk']
  const builds = [...names('0.2.0-beta.3'), ...phones].map(fixture)
  writeUpdateManifest(key, tag, folder, builds)
  const manifest = fs.readFileSync(path.join(folder, 'togle-update.json'))
  assert.ok(verify(pub, manifest, fs.readFileSync(path.join(folder, 'togle-update.json.sig'))))
  assert.deepEqual(JSON.parse(manifest), {
    schema: 1, tag, assets: Object.fromEntries(builds.map((file) => {
      const bytes = fs.readFileSync(file)
      return [path.basename(file), { sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length }]
    }))
  })
  writeUpdateManifest(key, 'v0.2.0', folder, names('0.2.0').map(fixture))

  const refused = (release, name) => assert.throws(() => writeUpdateManifest(key, release, folder, [fixture(name)]), /does not name an installer/, name)
  refused('v0.2.0-beta.4', phones[0])
  refused('v0.2.0', 'Togle-Native-0.2.0-arm64-v8a.apk')
  refused(tag, 'Togle-Native-0.2.0-beta.3-armeabi-v7a.apk')
  refused(tag, 'Togle-Android-0.2.0-beta.3.apk')
  refused(tag, 'Togle.Setup.0.2.0-beta.3.exe')
  fs.appendFileSync(builds[0], 'different bytes')
  assert.throws(() => writeUpdateManifest(key, tag, folder, [builds[0]]), /missing a valid release signature/)
})

test('the release tool binds a signed installer to its release tag', { skip: !shell && 'needs a POSIX shell with curl and openssl' }, async (t) => {
  const folder = scratch(t)
  const tag = 'v0.2.0'
  const [, installer] = installers
  const name = installer.bundle('0.2.0')
  const file = path.join(folder, name)
  const secret = path.join(folder, 'togle-release.key')
  const published = path.join(folder, 'togle-release.pub')
  fs.writeFileSync(file, bundles(tag)[name])
  const tool = async (...args) => {
    const result = await run(process.execPath, [repository('scripts/release-key.mjs'), ...args])
    assert.equal(result.code, 0, result.out)
  }
  await tool('keygen', folder)
  await tool('sign', secret, file)
  await tool('verify', published, file)
  await assert.rejects(tool('manifest', secret, 'v0.2.1', folder, file), /does not name an installer/)
  await tool('manifest', secret, tag, folder, file)
  await tool(installer.command, published, folder, tag)

  // The release is what the tool left in the folder.
  const release = await serve(t, { tag, builds: { [name]: bundles(tag)[name] }, intercept(request, req, res) {
    const asset = path.join(folder, path.basename(request))
    if (request.startsWith('releases/') || !fs.existsSync(asset)) return false
    res.end(fs.readFileSync(asset))
    return true
  } })
  const install = (address) => run(shell, [path.join(folder, installer.file)], {
    TOGLE_INSTALL_RELEASES: address, TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64'
  })
  const checked = await install(release.url)
  assert.equal(checked.code, 0, checked.out)
  assert.ok(checked.out.includes('Checked, not installed: ' + name))
  const next = await serve(t, { tag: 'v0.2.1' })
  const mismatch = await install(next.url)
  assert.notEqual(mismatch.code, 0, mismatch.out)
  assert.match(mismatch.out, /Expected Togle v0\.2\.0, but the release listing returned v0\.2\.1/)
})

for (const installer of installers) {
  const skip = !installer.program && (installer.file.endsWith('.ps1') ? 'needs Windows PowerShell' : 'needs a POSIX shell with curl and openssl')
  const bundle = installer.bundle('0.2.0')
  const changed = Object.fromEntries(Object.entries(bundles('v0.2.0')).map(([name, bytes]) => [name, Buffer.alloc(bytes.length, 123)]))
  const noStable = /No stable (Windows|Linux) release of Togle is available yet/
  const refusals = {
    'another release key': { release: { signer: other.key }, error: /does not match Togle's release key, so nothing was installed/ },
    'a release without a signed manifest': { release: { manifest: false }, error: /no signed installer manifest/ },
    'a manifest of another version': { release: { signedTag: 'v0.1.9' }, error: /signed release version does not match/ },
    'a package that the manifest leaves out': { release: { signedBuilds: {} }, error: /signed release details do not describe this installer/ },
    'a changed package': { release: { signedBuilds: changed }, error: /installer does not match the signed release/, downloads: true },
    'another release than its own': { tag: 'v0.2.1', error: /Expected Togle v0\.2\.1/ },
    'a draft': { release: { draft: true }, error: /This release is a draft/ },
    'an empty stable channel': { listing: '/missing', error: noStable },
    'a prerelease in the stable channel': { release: { tag: 'v0.2.0-beta.1' }, error: noStable },
    ...installer.refusals
  }
  test(`${installer.file} installs only what the release key signed`, { skip, concurrency: 4 }, async (t) => {
    const accepted = t.test('accepts the signed package', async (t) => {
      const release = await serve(t)
      const result = await dryRun(t, installer, release.origin + '/releases/latest')
      assert.equal(result.code, 0, result.out)
      assert.match(result.out, /Downloading .*\n(.*\n)*Signature checked\./)
      assert.ok(result.out.includes('Checked, not installed: ' + bundle), result.out)
    })
    const unpublished = t.test('refuses to run without a key', async (t) => {
      const script = path.join(scratch(t), installer.file)
      fs.copyFileSync(repository(installer.source), script)
      const result = await run(installer.program, installer.args(script), { TOGLE_INSTALL_RELEASES: 'http://127.0.0.1:9/never' })
      assert.notEqual(result.code, 0, result.out)
      assert.match(result.out, /no release key written in/)
    })
    await Promise.all([accepted, unpublished, ...Object.entries(refusals).map(([name, { release: options, listing = '/releases/latest', error, downloads = false, ...settings }]) =>
      t.test('refuses ' + name, async (t) => {
        const release = await serve(t, options)
        const result = await dryRun(t, installer, release.origin + listing, settings)
        assert.notEqual(result.code, 0, result.out)
        assert.match(result.out, error)
        assert.doesNotMatch(result.out, /Signature checked/)
        assert.equal(release.requests.includes(bundle), downloads, 'package downloads')
      }))])
  })
}

for (const installer of installers.slice(0, 2)) test(`${installer.file} recovers from an interrupted download and verifies the complete file`, {
  skip: !installer.program, concurrency: 2
}, async (t) => {
  const tag = 'v0.2.0-beta.1', bytes = Buffer.alloc(192 * 1024, 42), cut = 32768
  const file = installer.bundle(tag.slice(1))
  // Without curl.exe, Windows downloads the whole file again.
  const resumes = installer.program === shell || fs.existsSync(path.join(process.env.SystemRoot, 'System32', 'curl.exe'))
  await Promise.all([true, false].map((acceptsRange) => t.test(acceptsRange ? 'resume' : 'restart when the server ignores Range', async (t) => {
    const ranges = []
    const release = await serve(t, { tag, builds: { [file]: bytes }, intercept(name, req, res) {
      if (name !== file) return false
      const { range } = req.headers
      ranges.push(range)
      if (ranges.length === 1) {
        res.writeHead(200, { 'Content-Length': bytes.length })
        res.write(bytes.subarray(0, cut), () => setTimeout(() => res.destroy(), 60))
      } else if (range && acceptsRange) {
        res.writeHead(206, { 'Content-Range': `bytes ${cut}-${bytes.length - 1}/${bytes.length}`, 'Content-Length': bytes.length - cut })
        res.end(bytes.subarray(cut))
      } else {
        res.writeHead(200, { 'Content-Length': bytes.length }); res.end(bytes)
      }
      return true
    } })
    const result = await dryRun(t, installer, release.url, { tag })
    assert.equal(result.code, 0, result.out)
    assert.match(result.out, /Retrying the download of /)
    assert.match(result.out, /Signature checked\./)
    const range = resumes ? `bytes=${cut}-` : undefined
    assert.deepEqual(ranges, resumes && !acceptsRange ? [undefined, range, undefined] : [undefined, range])
  })))
})

test('a Command Prompt command installs the release of its script and passes on failures', { skip: !powershell && 'needs Windows Command Prompt' }, async (t) => {
  const [{ file, bundle }] = installers
  const tag = 'v0.2.0-beta.1'
  const command = (release, script) => run('cmd.exe', ['/d', '/s', '/c',
    `powershell -NoProfile -ExecutionPolicy Bypass -Command "iex (irm ${release.origin}/${script} -ErrorAction Stop)"`],
  { TOGLE_INSTALL_RELEASES: '', TOGLE_INSTALL_DRY_RUN: '1' }, { windowsVerbatimArguments: true })
  const good = await serve(t, { tag })
  const checked = await command(good, file)
  assert.equal(checked.code, 0, checked.out)
  assert.ok(checked.out.includes('Downloading Togle Native Preview ' + tag), checked.out)
  assert.ok(checked.out.includes('Checked, not installed: ' + bundle(tag.slice(1))), checked.out)
  assert.ok(good.requests.includes('releases/tags/' + tag))
  const rejected = await command(await serve(t, { tag, signer: other.key }), file)
  assert.notEqual(rejected.code, 0, rejected.out)
  assert.match(rejected.out, /does not match Togle's release key/)
  const missing = await command(good, 'missing.ps1')
  assert.notEqual(missing.code, 0, missing.out)
})

test('curl can pass the Linux script to a shell, which installs the release of that script', { skip: !shell && 'needs a POSIX shell with curl and openssl' }, async (t) => {
  const [, { file, bundle }] = installers
  const tag = 'v0.2.0-beta.1'
  const command = (release) => run(shell, ['-c', `curl -fsSL ${release.origin}/${file} | sh`],
    { TOGLE_INSTALL_RELEASES: '', TOGLE_INSTALL_DRY_RUN: '1', TOGLE_INSTALL_PLATFORM: 'linux-x64' })
  const good = await serve(t, { tag })
  const checked = await command(good)
  assert.equal(checked.code, 0, checked.out)
  assert.ok(checked.out.includes('Checked, not installed: ' + bundle(tag.slice(1))), checked.out)
  assert.ok(good.requests.includes('releases/tags/' + tag))
  const rejected = await command(await serve(t, { tag, signer: other.key }))
  assert.notEqual(rejected.code, 0, rejected.out)
  assert.match(rejected.out, /does not match Togle's release key/)
})

test('the Windows installer hands only a verified package to the updater and leaves no files behind', { skip: !powershell && 'needs Windows PowerShell' }, async (t) => {
  const folder = scratch(t, 'togle-win-native-')
  const tag = 'v0.2.0-beta.1'
  const [installer] = installers
  const name = installer.bundle(tag.slice(1))
  // An empty ZIP reaches the real updater's bundle layout check without running an executable.
  const emptyZip = Buffer.alloc(22)
  emptyZip.writeUInt32LE(0x06054b50)
  const appData = path.join(folder, 'local')
  const temporary = path.join(folder, 'temporary')
  fs.mkdirSync(temporary)
  const install = async (options) => {
    const release = await serve(t, { tag, builds: { [name]: emptyZip }, ...options })
    const result = await dryRun(t, installer, release.url, {
      tag, env: { TEMP: temporary, TMP: temporary, LOCALAPPDATA: appData, TOGLE_INSTALL_DRY_RUN: '' }
    })
    assert.notEqual(result.code, 0, result.out)
    assert.deepEqual(fs.readdirSync(temporary), [], 'temporary files')
    return result.out
  }
  assert.match(await install({ signer: other.key }), /does not match Togle's release key/)
  assert.match(await install({ signedBuilds: { [name]: Buffer.alloc(22, 1) } }), /installer does not match the signed release/)
  assert.equal(fs.existsSync(appData), false, 'unverified downloads never enter the updater')
  assert.match(await install(), /signed desktop bundle must contain only the Native client, host and Ghostty library/)
  assert.equal(fs.existsSync(path.join(appData, 'togle-native-preview')), false)
})

test('the Windows updater checks a first install with the one release key beside it', { skip: !powershell && 'needs Windows PowerShell' }, async (t) => {
  const folder = scratch(t)
  const tag = 'v0.2.0'
  const name = installers[0].bundle('0.2.0')
  const file = path.join(folder, name)
  fs.writeFileSync(file, bundles(tag)[name])
  fs.writeFileSync(file + '.sig', sign(key, bundles(tag)[name]))
  writeUpdateManifest(key, tag, folder, [file])
  fs.copyFileSync(repository('native/update-windows.ps1'), path.join(folder, 'update-windows.ps1'))
  const check = async (...keys) => {
    fs.rmSync(path.join(folder, 'release-key.pub'), { force: true })
    if (keys.length) fs.writeFileSync(path.join(folder, 'release-key.pub'), keys.join(''))
    return run('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command',
      "$ErrorActionPreference = 'Stop'; . ./update-windows.ps1; Assert-TogleNativeBootstrapSignature $env:TOGLE_TEST_TAG $env:TOGLE_TEST_BUNDLE ./togle-update.json ./togle-update.json.sig; 'verified'"],
    { TOGLE_TEST_TAG: tag, TOGLE_TEST_BUNDLE: file }, { cwd: folder })
  }
  assert.deepEqual(await check(pub), { code: 0, out: 'verified\r\n' })
  for (const [keys, error] of [
    [[], /from a trusted Togle checkout/],
    [[pub, other.pub], /no valid release key/],
    [[other.pub], /Signature verification failed/]
  ]) {
    const refused = await check(...keys)
    assert.notEqual(refused.code, 0, refused.out)
    assert.match(refused.out, error)
  }
})

test('the Linux desktop installer verifies a fresh install and an upgrade, and rolls back', {
  skip: !shell || process.platform !== 'linux' || !['x64', 'arm64'].includes(process.arch) ||
    spawnSync('cc', ['--version']).status !== 0
}, async (t) => {
  const home = scratch(t, 'togle-native-install-')
  const script = path.join(home, 'install-native-linux.sh')
  const dataHome = path.join(home, 'user data')
  const trace = path.join(home, 'native-calls')
  const install = path.join(dataHome, 'togle-native-dev-desktop')
  const launcher = path.join(install, 'togle-native-dev')
  const selected = path.join(install, 'selected')
  const neighbor = path.join(dataHome, 'another-program', 'keep')
  fs.mkdirSync(path.dirname(neighbor), { recursive: true })
  fs.writeFileSync(neighbor, 'data of another program')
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
  fs.writeFileSync(script, installScript('native-linux-installer', pub, tag).text)
  async function fromRelease(signer, releaseTag, builds, { intercept, signedBuilds, ...settings } = {}) {
    const release = await serve(t, { signer, tag: releaseTag, builds, intercept, signedBuilds })
    return run(shell, ['-c', 'cat "$TOGLE_TEST_INSTALL_SCRIPT" | sh'], {
      ...env, ...settings, TOGLE_TEST_INSTALL_SCRIPT: script, TOGLE_INSTALL_RELEASES: release.url
    })
  }
  const builds = { [archive(tag)]: first }
  const checked = await fromRelease(key, tag, builds, { TOGLE_INSTALL_DRY_RUN: '1' })
  assert.equal(checked.code, 0, checked.out)
  assert.ok(checked.out.includes('Checked, not installed: ' + archive(tag)))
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
    fs.readFileSync(repository('build/icon.svg'), 'utf8').replace(/\r\n/g, '\n').trim())
  assert.equal(fs.readFileSync(trace, 'utf8'), 'first:verify-update\nfirst:store-format\n')
  const firstRevision = fs.readFileSync(selected, 'utf8').trim()
  fs.unlinkSync(trace)

  fs.writeFileSync(script, installScript('native-linux-installer', pub, nextTag).text)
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
  assert.equal(fs.readFileSync(neighbor, 'utf8'), 'data of another program')
})

test('the Linux host installer sets up, upgrades and rolls back its own signed service', {
  skip: !shell || process.platform !== 'linux' || !['x64', 'arm64'].includes(process.arch) ||
    spawnSync('cc', ['--version']).status !== 0
}, async (t) => {
  const home = scratch(t, 'togle-native-host-install-')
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
  const neighbor = path.join(state, 'another-program', 'keep')
  fs.mkdirSync(path.dirname(neighbor), { recursive: true })
  fs.writeFileSync(neighbor, 'data of another program')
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
  const first = await serve(t, { tag: firstTag, builds: { [firstName]: firstBundle } })
  const next = await serve(t, { tag: nextTag, builds: { [nextName]: secondBundle } })
  const badSignature = await serve(t, { tag: firstTag, builds: { [firstName]: firstBundle }, intercept(name, req, res) {
    if (name !== firstName + '.sig') return false
    res.end(sign(other.key, firstBundle))
    return true
  } })
  const command = (release, settings = {}, flags = []) => run(shell, [script, ...flags],
    { ...env, TOGLE_INSTALL_RELEASES: release.url, ...settings })
  fs.writeFileSync(script, installScript('native-linux-host-installer', pub, firstTag).text)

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

  fs.writeFileSync(script, installScript('native-linux-host-installer', pub, nextTag).text)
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
  fs.writeFileSync(script, installScript('native-linux-host-installer', pub, 'v0.2.0').text)
  const stable = await command(offline, {}, ['--status'])
  assert.equal(stable.code, 0, stable.out)
  assert.match(stable.out, /Native Dev is stopped/)
  assert.equal(fs.readFileSync(occupied, 'utf8'), 'keep across the signed upgrade')
  assert.equal(fs.readFileSync(neighbor, 'utf8'), 'data of another program')
})
