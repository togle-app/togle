import type { RunnerUsage, UsageWindow } from './runner-usage'
import { CHAT_PROGRESS_CHARS, type ChatActivity } from './chat'
import { chatAttachments } from './remote-attachments'
import { isSessionPage, isSessionPageQuery, type SessionPage, type SessionPageQuery } from './session-pages'

/** Read-only reports inside the encrypted channel between paired devices. */
export type HistoryCursor = { session: string; recorded: boolean; before: string }
/** A reader that accepts compact replies lets the host refer to these entries by index. */
export type ChatCursor = { session: string; recorded: boolean; entries: string[]; compact?: true; token?: string; usageToken?: string | true }
/** A null `since` requests the recent page. `cursorToken` asks the host to remember the page (`true`) or reuse a previous cursor. */
export type PhoneQuery =
  | { kind: 'session'; task: string; view?: 'chat'; older?: HistoryCursor; longReplies?: true; since?: ChatCursor | null;
      cursorToken?: string | true; queueToken?: string; usageToken?: string | true; livePreview?: true; pictures?: true }
  | { kind: 'usage' }
  | SessionPageQuery

export const REMOTE_CHAT_REPLY_CHARS = 18_000
export const CHAT_PAGE_ENTRIES = 24
export const PROMPT_PREVIEW_CHARS = 104

export function chatTextLimits(chat: boolean, longReplies: boolean): { message: number; reply: number } {
  const message = chat ? 6_000 : 800
  return { message, reply: chat && longReplies ? REMOTE_CHAT_REPLY_CHARS : message }
}

export type PhoneReceipt = NonNullable<ChatActivity['delivery']>
export type PhoneActivity = ChatActivity

export type PhoneUsage = {
  readings: string[]
  limits: UsageWindow[]
  measured?: RunnerUsage
  limitsAt?: number
}

export type ChatUsage = PhoneUsage & { token?: string; unchanged?: true }
export const CHAT_USAGE_TOKEN_MIN_CHARS = 256

export function requestChatUsageToken(usage?: ChatUsage): string | true | undefined {
  return usage?.token ?? (usage && JSON.stringify(usage).length >= CHAT_USAGE_TOKEN_MIN_CHARS ? true : undefined)
}

export type PhoneDelivery = 'sent' | 'queued'

export type PhoneQueue = {
  revision: string
  messages: string[]
  canSend: boolean
  note?: string
}

export type PhoneSessionReport<CursorEntry extends string | number = string> = {
  kind: 'session'
  task: string
  runner?: string
  model?: string
  activity: PhoneActivity[]
  /** Replace on every recent page, even if no conversation rows changed. */
  progress?: string
  /** Context when one turn spans pages. Never a history row or a receipt. */
  prompt?: Pick<PhoneActivity, 'text' | 'at' | 'delivery'>
  usage: ChatUsage
  queue?: PhoneQueue
  /** Live rows displayed while the reader requests the saved conversation. */
  livePreview?: true
  /** Identifies the agent's conversation when a desktop switches between its record and the live log. */
  history?: { session: string; recorded: boolean; earlier?: string; before?: string; cursor?: CursorEntry[]; delta?: true; token?: string }
}

/** Showing earlier pages replaces the preview with the full, original message. */
export function promptPreview(report?: PhoneSessionReport | null): PhoneActivity | undefined {
  if (!report?.prompt || report.activity.some(entry => entry.kind === 'you' && !entry.queued)) return
  const { text, at, delivery } = report.prompt
  return { kind: 'you', text, at, delivery }
}

export type ChatFollowEvent = { report: PhoneSessionReport; receivedAt?: number } | { error?: 'request-time' }

export type PhoneUsageReport = {
  kind: 'usage'
  agents: { runner: string; name: string; usage: PhoneUsage }[]
}

export type PhoneReport = PhoneSessionReport | PhoneUsageReport | SessionPage

/** The wire reply can refer to the queue identified by the reader's `queueToken`. */
export type WirePhoneReport = (Omit<PhoneSessionReport<string | number>, 'queue'> & { queue?: PhoneQueue | 'unchanged' }) | PhoneUsageReport | SessionPage

export function isPhoneQuery(value: unknown): value is PhoneQuery {
  if (!value || typeof value !== 'object') return false
  const query = value as Record<string, unknown>
  return query.kind === 'usage' || isSessionPageQuery(query) || (query.kind === 'session' && typeof query.task === 'string' &&
    query.task.length > 0 && query.task.length <= 200 && (query.view === undefined || query.view === 'chat') &&
    (query.longReplies === undefined || (query.view === 'chat' && query.longReplies === true)) &&
    (query.pictures === undefined || (query.view === 'chat' && query.pictures === true)) &&
    (query.since === undefined || (query.view === 'chat' && query.older === undefined && (query.since === null || isChatCursor(query.since)))) &&
    (query.cursorToken === undefined || (query.since !== undefined &&
      (query.cursorToken === true || (query.since === null && historyId(query.cursorToken))))) &&
    (query.queueToken === undefined || (query.view === 'chat' && query.older === undefined && historyId(query.queueToken))) &&
    (query.usageToken === undefined || (query.since !== undefined && (query.usageToken === true || historyId(query.usageToken)))) &&
    (query.livePreview === undefined || (query.livePreview === true && query.since === null && query.cursorToken === true)) &&
    (query.older === undefined || (query.view === 'chat' && isHistoryCursor(query.older))))
}

const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === 'object' && !Array.isArray(value)

const historyId = (value: unknown): value is string => typeof value === 'string' && /^[\w-]{43}$/.test(value)

export function isHistoryCursor(value: unknown): value is HistoryCursor {
  return record(value) && historyId(value.session) && typeof value.recorded === 'boolean' && historyId(value.before)
}

const chatEntries = (value: unknown): value is string[] =>
  Array.isArray(value) && value.length <= CHAT_PAGE_ENTRIES && value.every(historyId)

export function isChatCursor(value: unknown): value is ChatCursor {
  return record(value) && historyId(value.session) && typeof value.recorded === 'boolean' && chatEntries(value.entries) &&
    (value.compact === undefined || value.compact === true) && (value.token === undefined || historyId(value.token)) &&
    (value.usageToken === undefined || value.usageToken === true || historyId(value.usageToken))
}

/** Use a cached page for a delta read only when its cursor describes every row. */
export function recentChatCursor(recent?: PhoneSessionReport): ChatCursor | null {
  const history = recent?.history
  if (!recent || !history?.cursor || history.before !== undefined || history.cursor.length !== recent.activity.length) return null
  const cursor: ChatCursor = { session: history.session, recorded: history.recorded, entries: history.cursor,
    token: history.token, compact: true, usageToken: requestChatUsageToken(recent.usage) }
  return isChatCursor(cursor) ? cursor : null
}

const words = (value: unknown, max: number): value is string =>
  typeof value === 'string' && value.length > 0 && value.length <= max

const timestamp = (value: unknown): value is number =>
  typeof value === 'number' && value > 0 && value < 8.64e15

const amount = (value: unknown): boolean => typeof value === 'number' && Number.isFinite(value) && value >= 0
const money = (value: unknown): boolean =>
  record(value) && typeof value.currency === 'string' && /^[A-Z]{3}$/.test(value.currency) && amount(value.amount)
const cost = (value: unknown): boolean =>
  record(value) && value.kind === 'cost' && ['api-tasks', 'agent-sessions', 'hermes-history', 'session'].includes(String(value.scope)) &&
  Array.isArray(value.amounts) && value.amounts.length <= 12 && value.amounts.every(money)

function isMeasurement(value: unknown): boolean {
  if (!record(value)) return false
  if (value.kind === 'unavailable') return ['signed-out', 'unsupported', 'temporary'].includes(String(value.reason))
  if (value.kind === 'cost') return cost(value)
  if (value.kind === 'tokens') return amount(value.total) && ['7d', 'session', 'all'].includes(String(value.period)) &&
    (value.apiEstimate === undefined || money(value.apiEstimate)) && (value.trackedApi === undefined || cost(value.trackedApi))
  return value.kind === 'providers' && (value.period === 'all' || value.period === 'session') &&
    Array.isArray(value.sources) && value.sources.length <= 20 && value.sources.every(source =>
      record(source) && words(source.provider, 80) && ['subscription', 'api', 'unknown'].includes(String(source.billing)) &&
      amount(source.tokens) && (source.cost === undefined || money(source.cost)))
}

export function isUsage(value: unknown): value is PhoneUsage {
  if (!record(value)) return false
  const { readings, limits } = value
  return Array.isArray(readings) && readings.length <= 24 && readings.every(line => words(line, 180)) &&
    (value.limitsAt === undefined || (typeof value.limitsAt === 'number' && Number.isSafeInteger(value.limitsAt))) &&
    (value.measured === undefined || isMeasurement(value.measured)) &&
    Array.isArray(limits) && limits.length <= 12 && limits.every(limit =>
      record(limit) && words(limit.label, 80) && typeof limit.usedPercent === 'number' &&
      Number.isFinite(limit.usedPercent) && limit.usedPercent >= 0 &&
      (limit.provider === undefined || words(limit.provider, 80)) &&
      (limit.resetsAt === undefined || timestamp(limit.resetsAt)))
}

export function isUsageReport(value: unknown): value is PhoneUsageReport {
  return record(value) && value.kind === 'usage' && Array.isArray(value.agents) && value.agents.length <= 20 &&
    value.agents.every(agent => record(agent) && words(agent.runner, 80) && words(agent.name, 80) && isUsage(agent.usage))
}

export function validChatUsageToken(value: unknown, since?: ChatCursor | null): boolean {
  if (!record(value) || (value.token !== undefined && !historyId(value.token))) return false
  return value.unchanged === undefined || (value.unchanged === true && historyId(value.token) && value.token === since?.usageToken &&
    Array.isArray(value.readings) && !value.readings.length && Array.isArray(value.limits) && !value.limits.length && value.measured === undefined)
}

export function isSessionHistory(value: unknown, count: number, since?: ChatCursor | null): boolean {
  if (!record(value) || !historyId(value.session) || typeof value.recorded !== 'boolean' ||
    (value.earlier !== undefined && !historyId(value.earlier)) || (value.before !== undefined && !historyId(value.before))) return false
  if (value.cursor === undefined) return value.delta === undefined && value.token === undefined
  if (value.before !== undefined || !chatEntries(value.cursor) || (value.token !== undefined && !historyId(value.token))) return false
  if (value.delta === undefined) return count === value.cursor.length
  if (value.delta !== true || !since || value.session !== since.session || value.recorded !== since.recorded) return false
  const known = new Set(since.entries)
  return count === value.cursor.filter(entry => !known.has(entry)).length
}

export function validLivePreview(report: Record<string, unknown>, since?: ChatCursor | null): boolean {
  const { history, livePreview } = report
  return livePreview === undefined || (livePreview === true && since === null && record(history) &&
    history.recorded === false && history.earlier === undefined && Array.isArray(history.cursor) && history.cursor.length > 0)
}

function isQueue(value: unknown): value is PhoneQueue {
  return record(value) && historyId(value.revision) && typeof value.canSend === 'boolean' &&
    Array.isArray(value.messages) && value.messages.length <= 20 && value.messages.every(message => words(message, 320)) &&
    (value.note === undefined || (typeof value.note === 'string' && value.note.length <= 220))
}

function sessionReport(value: unknown, task: string, since?: ChatCursor | null,
  phone?: Extract<PhoneQuery, { kind: 'session' }>): value is PhoneSessionReport {
  if (!record(value) || value.kind !== 'session' || value.task !== task || !isUsage(value.usage) ||
    (value.queue !== undefined && (!phone || !isQueue(value.queue))) ||
    !validChatUsageToken(value.usage, since) || !validLivePreview(value, since) ||
    !Array.isArray(value.activity) || value.activity.length > CHAT_PAGE_ENTRIES) return false
  if (phone && phone.view !== 'chat' && value.history !== undefined) return false
  if (value.progress !== undefined && ((phone && (phone.view !== 'chat' || phone.older)) ||
    !words(value.progress, CHAT_PROGRESS_CHARS))) return false
  const prompt = value.prompt
  if (prompt !== undefined && ((phone && (phone.view !== 'chat' || phone.older)) ||
    !record(prompt) || !words(prompt.text, PROMPT_PREVIEW_CHARS) ||
    (prompt.at !== undefined && !timestamp(prompt.at)) ||
    (prompt.delivery !== 'sent' && prompt.delivery !== 'delivered'))) return false
  const limits = chatTextLimits(!phone || phone.view === 'chat', !phone || phone.longReplies === true)
  return (value.model === undefined || words(value.model, 140)) && (value.runner === undefined || words(value.runner, 80)) &&
    (value.history === undefined || isSessionHistory(value.history, value.activity.length, since)) && value.activity.every(entry =>
      record(entry) && (entry.kind === 'you' || entry.kind === 'agent' || entry.kind === 'work') &&
      (words(entry.text, entry.kind === 'agent' ? limits.reply : limits.message) ||
        (entry.kind === 'you' && entry.text === '' && chatAttachments(entry.attachments) && entry.attachments.length > 0)) &&
      (entry.attachments === undefined || (entry.kind === 'you' && chatAttachments(entry.attachments))) &&
      (entry.id === undefined || Number.isSafeInteger(entry.id)) &&
      (entry.at === undefined || timestamp(entry.at)) &&
      (entry.queued === undefined || (entry.kind === 'you' && entry.queued === true && entry.delivery === 'sent')) &&
      (entry.replyTo === undefined || (entry.kind === 'you' && words(entry.replyTo, 200))) &&
      (entry.delivery === undefined || (entry.kind === 'you' && (entry.delivery === 'sent' || entry.delivery === 'delivered'))))
}

/** A reply can open only the conversation the controller asked for. */
export function isSessionReport(value: unknown, task: string, since?: ChatCursor | null): value is PhoneSessionReport {
  return sessionReport(value, task, since)
}

/** Phones and desktops read the same report, with the phone's requested page and limits. */
export function isPhoneReport(value: unknown, query: PhoneQuery, since?: ChatCursor | null): value is PhoneReport {
  if (query.kind === 'usage') return isUsageReport(value)
  if (query.kind === 'session-page') return isSessionPage(value, query)
  return sessionReport(value, query.task, since, query) && matchesHistoryPage(value, query.older)
}

export function matchesHistoryPage({ history }: PhoneSessionReport, older?: HistoryCursor): boolean {
  if (!older) return history?.before === undefined
  return history?.session === older.session && history.recorded === older.recorded &&
    history.before === older.before && history.earlier !== older.before
}

/** Resolve a session reply's cursor entries and queue against the data sent with the read. */
export function expandSessionReport(value: unknown, since?: ChatCursor | null, queue?: PhoneQueue): Record<string, unknown> | undefined {
  if (!record(value)) return
  let report = value
  const { history } = value
  if (record(history) && Array.isArray(history.cursor) && history.cursor.length <= CHAT_PAGE_ENTRIES &&
    history.cursor.some(entry => typeof entry === 'number')) {
    if (since?.compact !== true || history.delta !== true) return
    const cursor: string[] = []
    for (const entry of history.cursor) {
      if (historyId(entry)) cursor.push(entry)
      else if (typeof entry === 'number' && Number.isInteger(entry) && entry >= 0 && entry < since.entries.length)
        cursor.push(since.entries[entry])
      else return
    }
    report = { ...value, history: { ...history, cursor } }
  }
  if (report.queue !== 'unchanged') return report
  if (queue) return { ...report, queue }
}

export function decodeSessionReport(value: unknown, task: string, since?: ChatCursor | null): PhoneSessionReport | undefined {
  const report = expandSessionReport(value, since)
  return isSessionReport(report, task, since) ? report : undefined
}

export function decodePhoneReport(value: unknown, query: PhoneQuery, since?: ChatCursor | null, queue?: PhoneQueue): PhoneReport | undefined {
  const report = query.kind === 'session' ? expandSessionReport(value, since, queue) : value
  return isPhoneReport(report, query, since) ? report : undefined
}

export const sameHistory = (a: PhoneSessionReport['history'], b: PhoneSessionReport['history']): boolean =>
  !!a && !!b && a.session === b.session && a.recorded === b.recorded

type ChatPage = Pick<PhoneSessionReport, 'activity' | 'history'>

/** An empty temporary log tells us nothing about the conversation. A nonempty page must
 * keep its own cursor for the next delta even if the reader is showing more history. */
function emptyLivePage(report: PhoneSessionReport, cached: PhoneSessionReport): boolean {
  return report.task === cached.task && report.history?.recorded === false &&
    report.history.session === cached.history?.session && !report.activity.length && !!cached.activity.length
}

const cachedRows = ({ activity, history, prompt }: PhoneSessionReport) =>
  ({ activity, history, ...(prompt ? { prompt } : {}) })

/** For the next read, reuse the last nonempty page and its exact cursor as a pair.
 * Model, usage and other metadata can still change during an empty refresh. */
export function recentChatPage(report: PhoneSessionReport, cached?: PhoneSessionReport): PhoneSessionReport {
  return cached && emptyLivePage(report, cached) ? { ...report, ...cachedRows(cached) } : report
}

/** Rows already seen before the first row of an overlapping page. Queued prompts can disappear independently. */
export function chatRowsBefore(previous: ChatPage, current: ChatPage): PhoneActivity[] | undefined {
  const first = current.activity[0]
  if (!first || first.queued || !sameHistory(previous.history, current.history)) return
  const index = previous.activity.findIndex(entry => !entry.queued && entry.kind === first.kind && entry.at === first.at &&
    (first.id === undefined ? entry.text === first.text : entry.id === first.id))
  if (index >= 0) return previous.activity.slice(0, index).filter(entry => !entry.queued)
}

/** Keep the host's exact page for decoding updates and a separate view for the reader.
 * Live IDs differ from saved IDs. During a temporary loss of the file, show only rows
 * the same host timestamps after the saved page. Replace this tail on each refresh. */
export function chatView(report: PhoneSessionReport, shown?: PhoneSessionReport, previousPage?: PhoneSessionReport,
  loadedEarlier = false, liveRows = 0): { display: PhoneSessionReport; liveRows?: number } {
  if (!shown || shown.task !== report.task || !report.history || report.history.session !== shown.history?.session)
    return { display: report }
  const base = liveRows ? { ...shown, activity: shown.activity.slice(0, -liveRows) } : shown
  const last = base.activity.at(-1)
  let page: PhoneSessionReport
  let tail: PhoneActivity[]
  if (!report.history.recorded && (shown.history.recorded || emptyLivePage(report, shown))) {
    // Only append a contiguous suffix. An old or undated final row rules out a newer page.
    let start = report.activity.length
    while (start && last?.at && !last.queued && (report.activity[start - 1].at ?? 0) > last.at) start--
    if (start === report.activity.length)
      return { display: { ...report, ...cachedRows(shown) }, liveRows }
    page = { ...report, ...cachedRows(base) }
    tail = report.activity.slice(start)
  } else {
    page = keepChatHistory(report, base, previousPage, loadedEarlier)
    const end = page.activity.at(-1)
    // The file can be readable again before its writer has appended the live reply.
    if (!liveRows || !last || !end || last.at !== end.at || last.kind !== end.kind ||
      last.id !== end.id || last.text !== end.text) return { display: page }
    tail = shown.activity.slice(-liveRows)
  }
  const ids = new Set(page.activity.map(entry => entry.id))
  const activity = page.activity.concat(tail.map(entry => ids.has(entry.id) ? { ...entry, id: undefined } : entry))
  const { session, recorded, earlier } = page.history!
  return { display: { ...page, activity, history: { session, recorded, earlier } }, liveRows: tail.length }
}

/** A page can advance without taking the rows the reader already saw off screen. */
function keepChatHistory(report: PhoneSessionReport, shown: PhoneSessionReport, previousPage?: PhoneSessionReport,
  loadedEarlier = false): PhoneSessionReport {
  const history = report.history
  if (!history?.earlier) return report
  let previous = shown
  let prefix = chatRowsBefore(previous, report)
  // Keep automatic history bounded. Falling back to an actual page keeps its older cursor usable.
  if (!loadedEarlier && prefix && prefix.length + report.activity.length > CHAT_PAGE_ENTRIES * 4) {
    if (!previousPage) return report
    previous = previousPage
    prefix = chatRowsBefore(previous, report)
  }
  if (!prefix || (!prefix.length && previous.history?.earlier === history.earlier)) return report
  return { ...report, activity: [...prefix, ...report.activity],
    history: { session: history.session, recorded: history.recorded, earlier: previous.history?.earlier } }
}

/** Restore unchanged content from the page the reader already has. */
export function fillRecentReport<T extends ChatPage & { usage: ChatUsage }>(report: T, recent?: T): T {
  if (report.usage.unchanged) {
    if (!recent || recent.usage.unchanged || recent.usage.token !== report.usage.token || !report.usage.token ||
      !report.history || report.history.session !== recent.history?.session) throw new Error('The conversation is unavailable.')
    report = { ...report, usage: recent.usage }
  }
  const history = report.history
  if (!history?.delta) return report
  const cursor = recent?.history?.cursor
  if (!recent || !cursor || cursor.length !== recent.activity.length || !history.cursor || !sameHistory(recent.history, history))
    throw new Error('The conversation is unavailable.')
  if (!report.activity.length && history.cursor.length === cursor.length && history.cursor.every((entry, index) => entry === cursor[index]))
    return { ...report, activity: recent.activity, history: { ...history, delta: undefined } }
  const cached = new Map(cursor.map((entry, index) => [entry, recent.activity[index]]))
  let next = 0
  const activity = history.cursor.map(entry => cached.get(entry) ?? report.activity[next++])
  if (next !== report.activity.length || activity.some(entry => !entry)) throw new Error('The conversation is unavailable.')
  return { ...report, activity, history: { ...history, delta: undefined } }
}
