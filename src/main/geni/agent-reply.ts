import { calendarLimit, inboxLimit, type CalendarCheck } from '@shared/agent-request'
import { geniShort, type GeniEvidence } from '@shared/geni'
import type { CalendarPage } from './planner'
import { asData, digest } from './workspace'

type Row = Record<string, unknown>
const row = (value: unknown): value is Row => !!value && typeof value === 'object' && !Array.isArray(value)
const only = (value: Row, keys: string) => Object.keys(value).every(k => keys.split(' ').includes(k))
const short = (value: unknown, size: number): value is string =>
  typeof value === 'string' && !!value.trim() && value.length <= size && !/[\x00-\x08\x0b\x0c\x0e-\x1f]/.test(value)

export class InvalidCheck extends Error {
  constructor(message: string, readonly retryable = false) { super(message) }
}
const invalid = 'Couldn’t read the agent’s report. Check the MCP sign-in in this CLI profile and try again.'
function expect(ok: unknown): asserts ok {
  if (!ok) throw new InvalidCheck(invalid)
}

function result(id: string, evidence: GeniEvidence): Row {
  expect(evidence.kind === 'agent' && evidence.text.length <= 24_000)
  let reply: unknown
  try { reply = JSON.parse(evidence.text) } catch { throw new InvalidCheck(invalid) }
  expect(row(reply) && reply.jsonrpc === '2.0' && reply.id === id)
  if ('error' in reply) {
    const error = reply.error
    expect(only(reply, 'jsonrpc id error') && row(error) && only(error, 'code message') && short(error.message, 240))
    // Never surface a provider's arbitrary error string or a raw agent response.
    if (error.code === -32001) throw new InvalidCheck('Check the MCP connection and sign-in in this agent profile.')
    if (error.code === -32002) throw new InvalidCheck('The service was temporarily unavailable. Try again later.', true)
    if (error.code === -32003) throw new InvalidCheck('Choose a single account in this profile’s MCP connection.')
    throw new InvalidCheck(invalid)
  }
  expect(only(reply, 'jsonrpc id result') && row(reply.result))
  return reply.result
}

export function inboxReply(id: string, evidence: GeniEvidence) {
  const answer = result(id, evidence)
  const items = answer.items
  expect(only(answer, 'items') && Array.isArray(items) && items.length <= inboxLimit)
  for (const item of items) {
    expect(row(item) && only(item, 'threadId tenantId title sender urgent due next draft') &&
      short(item.title, 240) && short(item.next, 960) && (item.urgent === undefined || typeof item.urgent === 'boolean'))
    for (const name of ['threadId','tenantId','sender','due','draft']) {
      const value = item[name]
      expect(value === undefined || typeof value === 'string' && value.length <= (name === 'draft' ? 1400 : 240))
    }
  }
  return items
}

function instant(value: unknown): number {
  expect(typeof value === 'string' && /^\d{4}-\d{2}-\d{2}T(?:[01]\d|2[0-3]):[0-5]\d(?::[0-5]\d(?:\.\d{1,9})?)?(?:Z|[+-](?:0\d|1[0-4]):[0-5]\d)$/.test(value))
  const stamp = Date.parse(value)
  const date = value.slice(0,10)
  expect(Number.isFinite(stamp) && new Date(date + 'T00:00:00Z').toISOString().slice(0,10) === date)
  return stamp
}

function identifier(value: unknown) {
  expect(short(value, 1200) && /^[^\s<>"\\]+$/.test(value) && !/^(?:(?:unknown|n\/a|none|null|primary|default)$|https?:)/i.test(value) &&
    asData(value) === value)
  return value
}

export function calendarReply(id: string, check: CalendarCheck, evidence: GeniEvidence): { binding: string; page: CalendarPage } {
  const { calendar, from, to } = check
  const answer = result(id, evidence)
  const { complete, events } = answer
  expect(only(answer, 'calendarId complete events') && typeof complete === 'boolean' &&
    Array.isArray(events) && events.length <= calendarLimit && (complete || events.length))
  // Only scoped fingerprints of native identifiers enter Togle's calendar store.
  const binding = digest('calendar-source', calendar, identifier(answer.calendarId))
  const seen = new Set<string>()
  const page: CalendarPage = { from, to, complete, events: [] }
  for (const event of events) {
    expect(row(event) && only(event, 'id title start end') && short(event.title, 512))
    const remote = digest(binding, identifier(event.id))
    expect(!seen.has(remote))
    seen.add(remote)
    const start = instant(event.start)
    const end = instant(event.end)
    const minutes = Math.ceil((end - start) / 60_000)
    expect(end > start && start < to && end > from && minutes <= 366 * 1440)
    const title = geniShort(asData(event.title).replace(/https?:\/\/\S+/ig, '[link]')
      .replace(/[\w.+-]+@[\w.-]+\.[a-z]{2,}/ig, '[email]').replace(/\s+/g, ' ').trim(), 160)
    expect(title)
    page.events.push({ draft: { title, calendar, start, minutes, guests: [] }, readOnly: true,
      link: { calendar, remote, revision: digest(title, start, end) } })
  }
  return { binding, page }
}
