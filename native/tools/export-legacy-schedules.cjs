const { app } = require('electron')
const assert = require('node:assert/strict')
const path = require('node:path')
const { readCopy, writeCopy } = require('./legacy-copy.cjs')

const [source, destination, product, ...extra] = process.argv.slice(2)
const serviceNames = { email: 'Email', slack: 'Slack', jira: 'Jira' }
const repeat = new Set(['daily', 'weekdays', 'once'])

function restoreSchedule(job, policies, timezone) {
  const call = job.call
  const provider = typeof call?.target === 'string' && /^local\/(codex(?:-p-[a-f0-9]{20})?)$/.exec(call.target)
  const folder = call?.folder ?? policies.find(policy => policy.id === call?.target)?.folder
  const providerService = call?.kind === 'inbox' && typeof call.team?.role === 'string' &&
    Object.hasOwn(serviceNames, call.team.role) ? call.team.role : null
  if (!provider || !folder || !path.isAbsolute(folder) || !repeat.has(call?.timing) ||
      !Number.isSafeInteger(job.due) || job.due < 0 ||
      (!providerService && (call?.kind !== 'custom' || call.team || call.sources?.length))) return null
  const instructions = providerService
    ? 'Review unresolved requests and upcoming deadlines.'
    : typeof call.instructions === 'string' && call.instructions.trim()
  if (!instructions || Buffer.byteLength(instructions) > 12_000) return null
  const fields = Object.fromEntries(new Intl.DateTimeFormat('en-CA', {
    timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit',
    hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
  }).formatToParts(job.due).map(({ type, value }) => [type, value]))
  const title = providerService
    ? `${serviceNames[providerService]} review`
    : Array.from(instructions.split(/[\r\n]/, 1)[0].replace(/[\x00-\x1f\x7f]/g, ' ').trim()).slice(0, 40).join('')
  if (!title) return null
  return {
    id: job.id,
    due: Math.floor(job.due / 1000),
    schedule: {
      title, instructions, profile: provider[1], folder,
      first_day: `${fields.year}-${fields.month}-${fields.day}`,
      time: `${fields.hour}:${fields.minute}`, timezone, repeat: call.timing,
      ...(providerService ? { service: providerService } : {}),
    },
  }
}

async function exportSchedules() {
  const saved = await readCopy(source, 'geni.bin', destination, product, extra)
  assert(saved?.format === 1 && Array.isArray(saved.jobs) && Array.isArray(saved.policies), 'Invalid Geni schedule copy.')
  const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone
  const schedules = []
  let needsReview = 0
  for (const job of saved.jobs) {
    if (job.finished) continue
    assert(typeof job.id === 'string' && /^[a-f0-9]{24}$/.test(job.id), 'A legacy schedule ID is invalid.')
    const mapped = restoreSchedule(job, saved.policies, timezone)
    if (mapped) schedules.push(mapped)
    else needsReview++
  }
  await writeCopy(destination, { format: 'togle-legacy-schedules-1', schedules, needs_review: needsReview })
  console.log(`Exported ${schedules.length} paused schedules. ${needsReview} need review in the previous installation.`)
}

exportSchedules().then(() => app.exit(0), (error) => {
  console.error(error.message)
  app.exit(1)
})
