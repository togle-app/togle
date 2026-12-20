const { app } = require('electron')
const assert = require('node:assert/strict')
const { readCopy, writeCopy } = require('./legacy-copy.cjs')

const [source, destination, product, ...extra] = process.argv.slice(2)

function profileName(name) {
  assert(typeof name === 'string' && name.trim().length > 0 && name.length <= 60 &&
    !/[\x00-\x1f\x7f]/.test(name), 'An account name needs review in the previous installation.')
  return name.trim()
}

async function exportProfiles() {
  const saved = await readCopy(source, 'agent-profiles.bin', destination, product, extra)
  assert(saved && Array.isArray(saved.profiles) && saved.profiles.length <= 20, 'Invalid Togle agent profile list.')
  const profiles = saved.profiles.map(({ agent, id, name }) => {
    assert((agent === 'codex' || agent === 'claude') &&
      typeof id === 'string' && id.startsWith(agent + '-p-') && /^(codex|claude)-p-[a-f0-9]{20}$/.test(id),
    'A saved agent profile has an invalid ID.')
    return { id, agent, name: profileName(name) }
  })
  const defaultNames = Object.fromEntries(Object.entries(saved.defaultNames ?? {}).map(([agent, name]) => {
    assert(agent === 'codex' || agent === 'claude', 'A saved default profile has an invalid agent.')
    return [agent, profileName(name)]
  }))
  await writeCopy(destination, { profiles, defaultNames })
  console.log(`Exported ${profiles.length + Object.keys(defaultNames).length} account names and IDs.`)
}

exportProfiles().then(() => app.exit(0), (error) => {
  console.error(error.message)
  app.exit(1)
})
