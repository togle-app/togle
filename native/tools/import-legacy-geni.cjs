// Run with Electron as the owner of a disposable encrypted Togle Dev copy.
// No message content is passed in arguments, written to disk or printed.
const { app } = require('electron')
const { spawnSync } = require('node:child_process')
const { realpathSync, lstatSync } = require('node:fs')
const path = require('node:path')
const { decryptCopy } = require('./legacy-copy.cjs')
const { transfer, archive } = require('./legacy-geni.cjs')

const [copy, host, endpoint, ...args] = process.argv.slice(2)
const localCopy = endpoint === '--archive'
const source = localCopy ? undefined : args.shift()
const [mode, review, ...extra] = args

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
  const config = realpathSync(app.getPath('appData'))
  if (!lstatSync(copy).isFile() || ['togle-dev', 'togle-beta', 'togle'].some(name =>
    path.relative(path.join(config, name), folder) === '')) {
    throw new Error('Use a separate folder containing a copy of geni.bin and its Local State, when present.')
  }
  const read = () => decryptCopy(copy, 'geni.bin', 'Togle Dev')
  return localCopy ? archive({review, request, read}) : transfer({source, review, request, read})
}

run().then(result => {
  console.log(JSON.stringify(result))
  app.exit(0)
}, error => {
  console.error(error.code ? 'Could not open the copied Togle Dev data.' : error.message)
  app.exit(1)
})
