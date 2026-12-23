// The key Togle's releases are signed with, as the design asks: every update is signed with a key kept off every server,
// the app checks it before installing, and the public half is published so anyone can check a download.
//
// RSA-3072 with SHA-256 (PKCS #1 v1.5): Windows PowerShell 5.1, openssl and Node check it with nothing to install.
//   node scripts/release-key.mjs keygen <folder>            togle-release.key (keep it offline) and togle-release.pub
//   node scripts/release-key.mjs sign <key> <file>...       writes <file>.sig beside each file
//   node scripts/release-key.mjs verify <pub> <file>        checks <file>.sig
//   node scripts/release-key.mjs manifest <key> <tag> <folder> <file>...  signs the version and checksums for in-app updates
//   node scripts/release-key.mjs native-windows-installer <pub> <folder> [tag]     install-native-windows.ps1
//   node scripts/release-key.mjs native-linux-installer <pub> <folder> [tag]       install-native-linux.sh
//   node scripts/release-key.mjs native-linux-host-installer <pub> <folder> [tag]  install-native-linux-host.sh
// An install script gets the release with that tag. Without a tag it gets the latest stable release.
// Put the public key in native/release-key.pub before packaging so the app can check its updates.
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const scriptPath = fileURLToPath(import.meta.url)
const here = path.dirname(scriptPath)
const read = (file) => fs.readFileSync(path.join(here, '..', file), 'utf8')

/** The public key pinned by each Togle updater. */
export function pinnedReleaseKey() {
  return read('native/release-key.pub')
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

// The install script that each command writes. The worker from native/ installs the package after its signature is checked.
const installScripts = {
  'native-windows-installer': { file: 'install-native-windows.ps1', worker: 'native/update-windows.ps1' },
  'native-linux-installer': {
    file: 'install-native-linux.sh', worker: 'native/install-linux-desktop.sh', mode: 'native-desktop', icon: 'build/icon.svg'
  },
  'native-linux-host-installer': { file: 'install-native-linux-host.sh', worker: 'native/deploy-linux.sh', mode: 'native-host' }
}

/** With a tag, the script fetches exactly that release, including a public prerelease. */
export function installScript(command, pub, tag) {
  if (/-----BEGIN [^-\r\n]*PRIVATE KEY-----/.test(pub)) {
    throw new Error('Use the public release key (togle-release.pub) to generate the install scripts.')
  }
  const publicPem = crypto.createPublicKey(pub).export({ type: 'spki', format: 'pem' })
  if (tag !== undefined && !tag.trim()) throw new Error('The release tag must have a name.')
  // The tag occupies one URL path segment inside a quoted shell string.
  const target = tag === undefined ? 'latest' : 'tags/' + encodeURIComponent(tag).replace(/'/g, '%27')
  const { file, worker, mode, icon } = installScripts[command]
  if (file.endsWith('.ps1')) {
    const { modulus, exponent } = rsaParameters(publicPem)
    return {
      file,
      text: read('install/install.ps1')
        .replace('__TOGLE_RELEASE_MODULUS__', modulus).replace('__TOGLE_RELEASE_EXPONENT__', exponent)
        .replace('__TOGLE_RELEASE_TARGET__', target)
        .replace('__TOGLE_RELEASE_WINDOWS_PUBLIC_KEY__', publicPem.trim())
        .replace('__TOGLE_RELEASE_WINDOWS_WORKER__', Buffer.from(read(worker)).toString('base64'))
    }
  }
  // A shell script must end its lines with LF alone, even when this runs on a Windows checkout.
  const unix = (source) => read(source).replace(/\r\n/g, '\n')
  return {
    file,
    text: unix('install/install.sh')
      .replace('__TOGLE_RELEASE_PUBLIC_KEY__', publicPem.trim())
      .replace('__TOGLE_RELEASE_TARGET__', target).replace('__TOGLE_RELEASE_INSTALL_MODE__', mode)
      .replace('__TOGLE_RELEASE_NATIVE_WORKER__', () => unix(worker).trimEnd())
      .replace('__TOGLE_RELEASE_NATIVE_ICON__', () => icon ? unix(icon).trimEnd() : '')
  }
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
  } else if (Object.hasOwn(installScripts, command)) {
    if (rest.length < 2 || rest.length > 3) throw new Error(`Usage: node scripts/release-key.mjs ${command} <pub> <folder> [tag]`)
    const [pub, folder, tag] = rest
    const { file, text } = installScript(command, fs.readFileSync(pub, 'utf8'), tag)
    fs.mkdirSync(folder, { recursive: true })
    fs.writeFileSync(path.join(folder, file), text, { mode: 0o755 })
    console.log(`Wrote ${file} in`, folder)
  } else {
    console.error(`Usage: node scripts/release-key.mjs keygen|sign|verify|manifest|${Object.keys(installScripts).join('|')} …`)
    process.exitCode = 2
  }
}
