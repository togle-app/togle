// Run as the owner of a disposable encrypted Togle Dev copy.
// No message content is passed in arguments, written to disk or printed.
const { spawnSync } = require('node:child_process')
const { existsSync, realpathSync, lstatSync } = require('node:fs')
const { homedir } = require('node:os')
const path = require('node:path')
const { decryptCopy } = require('./legacy-copy.cjs')
const { transfer, archive } = require('./legacy-geni.cjs')

const [copy, host, endpoint, ...args] = process.argv.slice(2)
const localCopy = endpoint === '--archive'
const source = localCopy ? undefined : args.shift()
const [mode, review, ...extra] = args

// The folders in which the earlier desktop kept its data.
function appData() {
  if (process.platform === 'win32') return process.env.APPDATA ?? path.join(homedir(), 'AppData/Roaming')
  if (process.platform === 'darwin') return path.join(homedir(), 'Library/Application Support')
  return process.env.XDG_CONFIG_HOME || path.join(homedir(), '.config')
}

function request(command) {
  const child = spawnSync(host, localCopy ? ['--dev-geni-archive'] : [endpoint, 'dev-geni-history'], {
    input: JSON.stringify(command), encoding:'utf8', timeout:35000,
    maxBuffer:8192, windowsHide:true, shell:false,
  })
  if (child.status !== 0) {
    if (localCopy) throw new Error('Could not verify the separate Windows copy. No existing conversation was replaced.')
    throw new Error(mode === '--apply'
      ? 'The review could not be confirmed. Check the original sign-in and preview again.'
      : 'Check that the updated Native Dev host is running and Ask Geni has a signed-in Codex subscription.')
  }
  try {
    return JSON.parse(child.stdout)
  } catch {
    throw new Error('Update Togle Native Dev to import Ask Geni history.')
  }
}

async function run() {
  // The host accepts only a local pipe component on Windows. Unix uses
  // an absolute socket path. Never send a migration to a network pipe.
  const local = localCopy ? process.platform === 'win32' : endpoint && (process.platform === 'win32'
    ? /^[A-Za-z0-9-]+$/.test(endpoint)
    : path.isAbsolute(endpoint))
  if (!local || ![copy, host].every(item => item && path.isAbsolute(item)) ||
      path.basename(copy) !== 'geni.bin' || extra.length ||
      !(mode === '--preview' && !review || mode === '--apply' && review)) {
    throw new Error('Pass the absolute copied geni.bin and host executable, local endpoint, original ChatGPT source ID and --preview or --apply <review>.')
  }
  const folder = realpathSync(path.dirname(copy))
  const installed = ['togle-dev', 'togle-beta', 'togle'].map(name => path.join(appData(), name)).filter(existsSync)
  if (!lstatSync(copy).isFile() || installed.some(name => path.relative(realpathSync(name), folder) === '')) {
    throw new Error('Use a separate folder containing a copy of geni.bin and its Local State, when present.')
  }
  const read = () => decryptCopy(copy, 'geni.bin', 'Togle Dev')
  return localCopy ? archive({review, request, read}) : transfer({source, review, request, read})
}

run().then(result => {
  console.log(JSON.stringify(result))
}).catch(error => {
  console.error(error.code ? 'Could not open the copied Togle Dev data.' : error.message)
  process.exitCode = 1
})
