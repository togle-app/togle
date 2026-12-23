// The key Togle's releases are signed with, as the design asks: every update is signed with a key kept off every server,
// the app checks it before installing, and the public half is published so anyone can check a download.
//
// RSA-3072 with SHA-256 (PKCS #1 v1.5): Windows PowerShell 5.1, openssl and Node check it with nothing to install.
//   node scripts/release-key.mjs keygen <folder>            togle-release.key (keep it offline) and togle-release.pub
//   node scripts/release-key.mjs sign <key> <file>...       writes <file>.sig beside each file
//   node scripts/release-key.mjs verify <pub> <file>        checks <file>.sig
//   node scripts/release-key.mjs manifest <key> <tag> <folder> <file>...  signs the version and checksums for in-app updates
//   node scripts/release-key.mjs installers <pub> <folder> [tag]  install.ps1 and install.sh for a tag or the latest stable release
//   node scripts/release-key.mjs native-linux-installer <pub> <folder> [tag]  opt-in install-native-linux.sh
//   node scripts/release-key.mjs native-windows-installer <pub> <folder> [tag]  opt-in install-native-windows.ps1
// Put the public key in src/main/release-key.ts before packaging so the app can check its updates.
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const scriptPath = fileURLToPath(import.meta.url)
const here = path.dirname(scriptPath)

/** The public key pinned by each Togle updater. */
export function pinnedReleaseKey() {
  return fs.readFileSync(path.join(here, '../src/main/release-key.ts'), 'utf8')
    .match(/-----BEGIN PUBLIC KEY-----[\s\S]*?-----END PUBLIC KEY-----/)?.[0].replace(/\r\n/g, '\n') ?? ''
}

export function generate() {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 3072, publicExponent: 0x10001 })
  return {
    key: privateKey.export({ type: 'pkcs8', format: 'pem' }),
    pub: publicKey.export({ type: 'spki', format: 'pem' })
  }
}

export const sign = (key, data) => crypto.sign('sha256', data, key)
export const verify = (pub, data, signature) => crypto.verify('sha256', data, pub, signature)

// The command-line shell installer reads this layout with POSIX tools.
export const encodeUpdateManifest = (tag, assets) => Buffer.from(JSON.stringify({ schema: 1, tag, assets }, null, 2) + '\n')

export function writeUpdateManifest(key, tag, folder, files) {
  if (!/^v\d+\.\d+\.\d+(?:-beta\.\d+)?$/.test(tag) || !files.length) throw new Error('Provide a release tag and its signed installers.')
  const version = tag.slice(1)
  const names = new Set([
    `Togle.Setup.${version}.exe`, `Togle Setup ${version}.exe`, `Togle-${version}.AppImage`, `Togle-${version}-x64.AppImage`,
    `Togle-${version}-mac.zip`, `Togle-${version}-arm64-mac.zip`, `Togle-${version}-x64-mac.zip`,
    `Togle-${version}-linux-x64-host.tar.gz`, `Togle-${version}-linux-arm64-host.tar.gz`, `Togle-Android-${version}.apk`,
    `Togle-Native-${version}-linux-x64-host.tar.gz`, `Togle-Native-${version}-linux-arm64-host.tar.gz`,
    `Togle-Native-${version}-linux-x64-desktop.tar.gz`, `Togle-Native-${version}-linux-arm64-desktop.tar.gz`,
    `Togle-Native-${version}-windows-x64-host.zip`, `Togle-Native-${version}-windows-arm64-host.zip`,
    `Togle-Native-${version}-windows-x64-desktop.zip`, `Togle-Native-${version}-windows-arm64-desktop.zip`,
    `Togle-Native-${version}-arm64-mac.zip`, `Togle-Native-${version}-x64-mac.zip`
  ])
  if (tag.includes('-beta.')) {
    names.add(`Togle-Native-${version}-arm64-v8a.apk`)
    names.add(`Togle-Native-${version}-x86_64.apk`)
  }
  const publicKey = crypto.createPublicKey(key)
  const assets = {}
  for (const file of files) {
    const name = path.basename(file)
    if (!names.delete(name)) throw new Error(`${name} is duplicated or does not name an installer for ${tag}.`)
    const data = fs.readFileSync(file)
    if (!data.length || !verify(publicKey, data, fs.readFileSync(file + '.sig'))) throw new Error(`${name} is missing a valid release signature.`)
    assets[name] = { sha256: crypto.createHash('sha256').update(data).digest('hex'), size: data.length }
  }
  const manifest = encodeUpdateManifest(tag, assets)
  fs.mkdirSync(folder, { recursive: true })
  const output = path.join(folder, 'togle-update.json')
  fs.writeFileSync(output, manifest)
  fs.writeFileSync(output + '.sig', sign(key, manifest))
}

/** The public key as PowerShell 5.1 imports it: the modulus and exponent, in base64. */
export function rsaParameters(pub) {
  const jwk = crypto.createPublicKey(pub).export({ format: 'jwk' })
  const b64 = (value) => Buffer.from(value, 'base64url').toString('base64')
  return { modulus: b64(jwk.n), exponent: b64(jwk.e) }
}

/** With a tag, the scripts fetch exactly that release, including a public prerelease. */
export function installers(pub, tag, { nativeLinux = false, nativeLinuxHost = false, nativeWindows = false } = {}) {
  if (/-----BEGIN [^-\r\n]*PRIVATE KEY-----/.test(pub)) {
    throw new Error('Use the public release key (togle-release.pub) to generate the install scripts.')
  }
  const publicPem = crypto.createPublicKey(pub).export({ type: 'spki', format: 'pem' })
  const { modulus, exponent } = rsaParameters(publicPem)
  if (tag !== undefined && !tag.trim()) throw new Error('The release tag must have a name.')
  // The tag occupies one URL path segment inside a quoted shell string.
  const target = tag === undefined ? 'latest' : 'tags/' + encodeURIComponent(tag).replace(/'/g, '%27')
  // The first four beta builds used the regular Togle installation identity.
  const beta = /^v?\d+\.\d+\.\d+-beta\.\d+$/.test(tag ?? '') && !/^v?0\.1\.0-beta\.[1-4]$/.test(tag)
  const channel = beta ? 'beta' : 'default'
  const nativeWorker = nativeLinuxHost ? 'deploy-linux.sh' : nativeLinux ? 'install-linux-desktop.sh' : ''
  const ps1 = fs.readFileSync(path.join(here, '..', 'install', 'install.ps1'), 'utf8')
    .replace('__TOGLE_RELEASE_MODULUS__', modulus).replace('__TOGLE_RELEASE_EXPONENT__', exponent)
    .replace('__TOGLE_RELEASE_TARGET__', target).replace('__TOGLE_RELEASE_INSTALL_CHANNEL__', channel)
    .replace('__TOGLE_RELEASE_WINDOWS_MODE__', nativeWindows ? 'native-desktop' : 'legacy')
    .replace('__TOGLE_RELEASE_WINDOWS_PUBLIC_KEY__', nativeWindows ? publicPem.trim() : '')
    .replace('__TOGLE_RELEASE_WINDOWS_WORKER__', nativeWindows
      ? fs.readFileSync(path.join(here, '..', 'native', 'update-windows.ps1')).toString('base64')
      : '')
  // A shell script must end its lines with LF alone, even when this runs on a Windows checkout.
  const sh = fs.readFileSync(path.join(here, '..', 'install', 'install.sh'), 'utf8').replace(/\r\n/g, '\n')
    .replace('__TOGLE_RELEASE_PUBLIC_KEY__', publicPem.trim())
    .replace('__TOGLE_RELEASE_TARGET__', target).replace('__TOGLE_RELEASE_INSTALL_CHANNEL__', channel)
    .replace('__TOGLE_RELEASE_INSTALL_MODE__', nativeLinuxHost ? 'native-host' : nativeLinux ? 'native-desktop' : 'auto')
    .replace('__TOGLE_RELEASE_NATIVE_WORKER__', () => nativeWorker
      ? fs.readFileSync(path.join(here, '..', 'native', nativeWorker), 'utf8').replace(/\r\n/g, '\n').trimEnd()
      : '')
    .replace('__TOGLE_RELEASE_NATIVE_ICON__', () => nativeLinux
      ? fs.readFileSync(path.join(here, '..', 'build', 'icon.svg'), 'utf8').replace(/\r\n/g, '\n').trimEnd()
      : '')
  return { ps1, sh }
}

if (process.argv[1] && path.resolve(process.argv[1]) === scriptPath) {
  const [command, ...rest] = process.argv.slice(2)
  if (command === 'keygen') {
    const folder = path.resolve(rest[0] ?? '.')
    const { key, pub } = generate()
    fs.writeFileSync(path.join(folder, 'togle-release.key'), key, { mode: 0o600, flag: 'wx' })
    fs.writeFileSync(path.join(folder, 'togle-release.pub'), pub, { flag: 'wx' })
    console.log(`Wrote togle-release.key (keep it off every server and computer that builds) and togle-release.pub in ${folder}`)
  } else if (command === 'sign') {
    const key = fs.readFileSync(rest[0], 'utf8')
    for (const file of rest.slice(1)) {
      fs.writeFileSync(file + '.sig', sign(key, fs.readFileSync(file)))
      console.log('signed', file)
    }
  } else if (command === 'verify') {
    const ok = verify(fs.readFileSync(rest[0], 'utf8'), fs.readFileSync(rest[1]), fs.readFileSync(rest[1] + '.sig'))
    console.log(ok ? 'good signature' : 'BAD SIGNATURE')
    process.exitCode = ok ? 0 : 1
  } else if (command === 'manifest') {
    if (rest.length < 4) throw new Error('Usage: node scripts/release-key.mjs manifest <key> <tag> <folder> <file>...')
    const [key, tag, folder, ...files] = rest
    writeUpdateManifest(fs.readFileSync(key, 'utf8'), tag, folder, files)
    console.log(`Signed update manifest for ${tag}.`)
  } else if (['installers', 'native-linux-installer', 'native-linux-host-installer', 'native-windows-installer'].includes(command)) {
    if (rest.length < 2 || rest.length > 3) throw new Error(`Usage: node scripts/release-key.mjs ${command} <pub> <folder> [tag]`)
    const nativeLinux = command === 'native-linux-installer'
    const nativeLinuxHost = command === 'native-linux-host-installer'
    const nativeWindows = command === 'native-windows-installer'
    const { ps1, sh } = installers(fs.readFileSync(rest[0], 'utf8'), rest[2], { nativeLinux, nativeLinuxHost, nativeWindows })
    fs.mkdirSync(rest[1], { recursive: true })
    if (nativeLinux) {
      fs.writeFileSync(path.join(rest[1], 'install-native-linux.sh'), sh, { mode: 0o755 })
      console.log('Wrote install-native-linux.sh in', rest[1])
    } else if (nativeLinuxHost) {
      fs.writeFileSync(path.join(rest[1], 'install-native-linux-host.sh'), sh, { mode: 0o755 })
      console.log('Wrote install-native-linux-host.sh in', rest[1])
    } else if (nativeWindows) {
      fs.writeFileSync(path.join(rest[1], 'install-native-windows.ps1'), ps1)
      console.log('Wrote install-native-windows.ps1 in', rest[1])
    } else {
      fs.writeFileSync(path.join(rest[1], 'install.ps1'), ps1)
      fs.writeFileSync(path.join(rest[1], 'install.sh'), sh, { mode: 0o755 })
      console.log('Wrote install.ps1 and install.sh in', rest[1])
    }
  } else {
    console.error('Usage: node scripts/release-key.mjs keygen|sign|verify|manifest|installers|native-linux-installer|native-linux-host-installer|native-windows-installer …')
    process.exitCode = 2
  }
}
