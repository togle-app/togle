const { app } = require('electron')
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { readCopy, writeCopy } = require('./legacy-copy.cjs')

const [source, destination, product, profile, thread, ...extra] = process.argv.slice(2)

async function exportOwner() {
  assert(/^(codex|codex-p-[a-f0-9]{20})$/.test(profile) &&
    /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(thread),
  'Pass the original Codex profile ID and conversation ID.')
  const saved = await readCopy(source, 'agent-profiles.bin', destination, product, extra)
  assert(profile === 'codex' || saved.profiles?.some(row => row.agent === 'codex' && row.id === profile),
    'The source installation has no such Codex profile.')
  const key = createHash('sha256').update(`${profile}:${thread}`).digest('hex')
  const tag = saved.origins?.[key]
  assert(typeof tag === 'string' && /^[a-f0-9]{32}$/.test(tag),
    'The source installation has no account binding for this conversation.')
  await writeCopy(destination, { format: 'togle-legacy-codex-owner-1', profile, thread, tag })
  console.log('Exported the saved Codex account binding for one conversation.')
}

exportOwner().then(() => app.exit(0), (error) => {
  console.error(error.message)
  app.exit(1)
})
