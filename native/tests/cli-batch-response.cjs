// The test CLI records the exact input it received on stdin. Emit one final
// response on stdout, like a scheduled one-shot command in that same folder.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

const [variable, log] = process.argv.slice(2)
const provider = {HERMES_HOME: 'hermes', CLAUDE_CONFIG_DIR: 'claude'}[variable]
assert(provider)
assert.equal(path.dirname(log), process.env[variable])
const [folder, name, args, ...body] = fs.readFileSync(log, 'utf8').trimEnd().split(/\r?\n/)
assert.equal(fs.realpathSync(folder), fs.realpathSync(process.cwd()))
assert.equal(name, variable)
assert.equal(args, provider === 'hermes' ? 'chat --query-file - --oneshot --source tool' : '--print --output-format text')
const prompt = body.join('\n')
const query = body.at(-1)
if (prompt.startsWith('Prepare a concise agenda,')) {
  process.stdout.write('Fixture agenda prepared by ' + provider + '.')
} else if (query.startsWith('{') && query.includes('calendar.list')) {
  const check = JSON.parse(query)
  assert.equal(check.params.readOnly, true)
  const start = Date.parse(check.params.to) - 6 * 60 * 60 * 1000
  const events = Array.from({length: 24}, (_, index) => ({
    id: provider + '-' + index,
    title: provider + ' planning meeting ' + (index + 1) + ' with cross-team review, agenda and open decisions for the next cycle',
    start: new Date(start + index * 5 * 60 * 1000).toISOString(),
    end: new Date(start + (index + 1) * 5 * 60 * 1000).toISOString(),
  }))
  const complete = !fs.existsSync(path.join(folder, provider + '-partial-report'))
  const text = JSON.stringify({jsonrpc: '2.0', id: check.id,
    result: {calendarId: provider + '-team-calendar', complete: true, events}})
  fs.appendFileSync(path.join(folder, 'cli-service-runs.jsonl'), JSON.stringify({provider, id: check.id}) + '\n')
  process.stdout.write(complete ? text : text.slice(0, -16))
} else {
  assert.equal(prompt, 'Check the scheduled terminal fixture')
  process.stdout.write('Finished the scheduled task with ' + provider + '.')
}
