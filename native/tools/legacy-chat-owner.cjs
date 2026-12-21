const { app } = require('electron')
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { readCopy, writeCopy } = require('./legacy-copy.cjs')

async function exportOwner(provider) {
  const [source, destination, product, profile, thread, ...extra] = process.argv.slice(2)
  const profilePattern = provider === 'codex' ? /^codex-p-[a-f0-9]{20}$/ : /^claude-p-[a-f0-9]{20}$/
  assert((profile === provider || profilePattern.test(profile)) &&
    /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(thread),
  'Pass the original agent profile ID and conversation ID.')
  const saved = await readCopy(source, 'agent-profiles.bin', destination, product, extra)
  assert(profile === provider || saved.profiles?.some(row => row.agent === provider && row.id === profile),
    'The source installation has no such agent profile.')
  const key = createHash('sha256').update(`${profile}:${thread}`).digest('hex')
  const tag = saved.origins?.[key]
  assert(typeof tag === 'string' && /^[a-f0-9]{32}$/.test(tag),
    'The source installation has no account binding for this conversation.')
  await writeCopy(destination, { format: `togle-legacy-${provider}-owner-1`, profile, thread, tag })
  console.log('Exported the saved account binding for one conversation.')
}

exports.run = provider => {
  exportOwner(provider).then(() => app.exit(0), (error) => {
    console.error(error.message)
    app.exit(1)
  })
}
