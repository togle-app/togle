import path from 'node:path'
import { createHash } from 'node:crypto'
import { modelLine } from '@shared/model-words'
import { chatProgress, chatReply } from '@shared/chat'
import { splitQuote } from '@shared/quote'
import { chatCursorToken } from '@shared/chat-cursor-token'
import { phoneQueueToken } from '@shared/phone-queue-token'
import { isChatPicture, splitPictures } from '@shared/pasted-pictures'
import { ATTACHMENT_COUNT, attachmentName, isReceivedPicture, type ChatAttachment } from '@shared/remote-attachments'
import { CHAT_PAGE_ENTRIES, CHAT_USAGE_TOKEN_MIN_CHARS, PROMPT_PREVIEW_CHARS, chatTextLimits, type ChatCursor, type ChatUsage, type PhoneActivity, type PhoneQuery, type PhoneQueue, type PhoneUsage, type WirePhoneReport } from '@shared/phone-report'
import { commandsWithApproval, hasActiveTurn, stepsLine, type AgentQueuedPrompt, type LogEntry, type ModelInfo, type TaskDetail, type TaskHistory, type TaskView } from '@shared/runner'
import { formatAgentMoney, type CostReading, type RunnerUsage, type UsageWindow } from '@shared/runner-usage'
import { hideSecrets } from './share'
import type { PictureSource } from './attachments'

export interface PhoneReportSources {
  detail(key: string): Promise<TaskDetail>
  history(key: string, all: boolean, sessionId: string, before?: string): Promise<TaskHistory | null>
  picture?(key: string, id: string): Promise<{ type: string; data: string } | null>
  model(key: string, sessionId: string): Promise<ModelInfo | null>
  usage(runner: string, sessionId?: string, view?: 'chat'): Promise<RunnerUsage>
  limits(runner: string): UsageWindow[]
  limitsAt?(runner: string): number | undefined
  queue?(key: string): PhoneQueue | undefined
}

/** The host rejected the message before handing it to either the agent or its queue. */
export class PhoneMessageNotDispatched extends Error {}

export class ReportSessionChanged extends Error {
  constructor() { super('The conversation changed while it was being read.') }
}

/** A queue action from the phone applies only to the list it actually saw. */
export function queueRevision(messages: string[]): string {
  return createHash('sha256').update(JSON.stringify(messages)).digest('base64url')
}

const tokens = new Intl.NumberFormat()
const text = (value: string, max: number) => hideSecrets(value.trim()).slice(0, max)
const CHAT_HISTORY_PREVIEW_MS = 180
const HISTORY_PENDING = Symbol()

function historyOrPreview(reading: Promise<TaskHistory | null>) {
  let timer: ReturnType<typeof setTimeout>
  const wait = new Promise<typeof HISTORY_PENDING>(resolve => {
    timer = setTimeout(() => resolve(HISTORY_PENDING), CHAT_HISTORY_PREVIEW_MS)
  })
  return Promise.race([reading, wait]).finally(() => clearTimeout(timer))
}

function cost(reading: CostReading) {
  if (!reading.amounts.length) return ''
  const label = reading.scope === 'agent-sessions' ? 'reported cost' : 'API cost'
  return (reading.estimated ? '≈ ' : '') + reading.amounts.map(formatAgentMoney).join(' + ') +
    ' ' + label + (reading.partial ? ' · partial' : '')
}

function readings(value: RunnerUsage): string[] {
  if (value.kind === 'providers') {
    return value.sources.slice(0, 20).map(source => {
      const provider = source.provider + (source.billing === 'subscription' ? ' subscription' : source.billing === 'api' ? ' API' : '')
      const amount = source.cost
        ? (source.estimated ? '≈ ' : '') + formatAgentMoney(source.cost)
        : tokens.format(source.tokens) + ' tokens'
      return provider + ' · ' + amount
    })
  }
  if (value.kind === 'tokens') {
    const scope = value.period === '7d' ? 'Last 7 days' : value.period === 'all' ? 'All time' : ''
    const total = [tokens.format(value.total) + ' tokens', scope].filter(Boolean).join(' · ')
    if (value.period === 'all' && value.apiEstimate) {
      return [total, '≈ ' + formatAgentMoney(value.apiEstimate) + (value.partial ? ' partial API estimate' : ' estimated API cost')]
    }
    return value.period !== 'all' && value.trackedApi ? [total, cost(value.trackedApi)] : [total]
  }
  return value.kind === 'cost' ? [cost(value)] : []
}

async function usage(source: PhoneReportSources, runner: string, accountUsage: boolean, sessionId?: string, desktop = false): Promise<PhoneUsage> {
  const value = await source.usage(runner, sessionId, sessionId === undefined ? undefined : 'chat')
    .catch((): RunnerUsage => ({ kind: 'unavailable', reason: 'temporary' }))
  const scoped = value.kind === 'cost' ? value.scope === 'session'
    : (value.kind === 'tokens' || value.kind === 'providers') && value.period === 'session'
  if (!accountUsage && (!sessionId || !scoped)) return { readings: [], limits: [] }
  const visible: RunnerUsage = sessionId && !scoped ? { kind: 'unavailable', reason: 'unsupported' }
    : sessionId && value.kind === 'tokens' && value.period === 'session' && value.trackedApi?.scope !== 'session'
      ? { ...value, trackedApi: undefined } : value
  const limits = (accountUsage ? source.limits(runner) : [])
    .filter(window => Number.isFinite(window.usedPercent) && window.usedPercent >= 0)
    .slice(0, 12)
    .map(window => ({
      label: text(desktop ? window.label : [window.provider, window.label].filter(Boolean).join(' '), 80) || 'Account limit',
      ...(desktop && window.provider ? { provider: text(window.provider, 80) } : {}),
      usedPercent: window.usedPercent,
      ...(typeof window.resetsAt === 'number' && Number.isFinite(window.resetsAt) && window.resetsAt > 0 ? { resetsAt: window.resetsAt } : {}),
    }))
  const measured = visible.kind === 'providers' ? {
    ...visible, sources: visible.sources.slice(0, 20).map(source => ({ ...source, provider: text(source.provider, 80) || 'Provider' }))
  } : visible
  const limitsAt = desktop && accountUsage && !sessionId && limits.length ? source.limitsAt?.(runner) : undefined
  return { ...(limitsAt ? { limitsAt } : {}), readings: readings(visible).map(line => text(line, 180)).filter(Boolean), limits, ...(desktop || (accountUsage && !sessionId) ? { measured } : {}) }
}

function compactChatUsage(usage: PhoneUsage, session: string, requested?: string | true): ChatUsage {
  if (requested === undefined) return usage
  const snapshot = JSON.stringify(usage)
  if (snapshot.length < CHAT_USAGE_TOKEN_MIN_CHARS) return usage
  const token = createHash('sha256').update(session).update(snapshot).digest('base64url')
  return token === requested ? { readings: [], limits: [], token, unchanged: true } : { ...usage, token }
}

const historyBoundary = (entry: LogEntry): string => createHash('sha256').update(JSON.stringify([entry.id, entry.at, entry.kind])).digest('base64url')

type ChatRow = { kind: PhoneActivity['kind']; raw: string; from: LogEntry }

/** A work summary is one row, anchored to the first step for paging. Stop walking the
 * conversation as soon as we have enough rows, even when a live log holds hours of work. */
function* recentRows(log: LogEntry[], end: number): Generator<ChatRow, void> {
  while (end > 0) {
    const entry = log[end - 1]
    if (entry.kind === 'you' || entry.kind === 'agent') {
      yield { kind: entry.kind, raw: entry.text, from: entry }
      end--
      continue
    }
    let start = end - 1
    while (start > 0) {
      const { kind } = log[start - 1]
      if (kind === 'you' || kind === 'agent') break
      start--
    }
    const raw = stepsLine(log.slice(start, end))
    if (raw) yield { kind: 'work', raw, from: log[start] }
    end = start
  }
}

/** Send one bounded page of messages and work summaries. Register pictures only for entries being read. */
function activity(log: LogEntry[], end: number, chat: boolean, more: boolean, longReplies: boolean, picture?: (source: PictureSource) => string,
  queued?: AgentQueuedPrompt[], continuation?: string): { entries: PhoneActivity[]; earlier?: string } {
  const { message: max, reply: maxReply } = chatTextLimits(chat, longReplies)
  const item = ({ kind, raw, from }: ChatRow): PhoneActivity | undefined => {
    let attachments: ChatAttachment[] = []
    if (kind === 'you' && picture) {
      const images = from.images?.slice(0, ATTACHMENT_COUNT) ?? []
      const said = splitPictures(images.some(id => id.startsWith('image:')) ? raw.replace(/\[Image #\d+\]\s*/g, '') : raw)
      raw = said.words
      attachments = [
        ...images.map((value, index) => ({ name: `Picture ${index + 1}`, picture: picture({ kind: 'record', value }) })),
        ...said.files.slice(0, ATTACHMENT_COUNT - images.length).map(value => {
          const name = attachmentName(hideSecrets(value.split(/[\\/]/).at(-1) ?? 'Attachment'))
          return { name, ...(isChatPicture(value) || isReceivedPicture(value)
            ? { picture: picture({ kind: 'file', value }) } : {}) }
        })
      ]
    }
    const words = hideSecrets(raw.trim())
    if (!words && !attachments.length) return
    const message = chat && kind === 'agent' ? chatReply(words, maxReply)
      : words.length > max ? words.slice(0, max - 1) + '…' : words
    return { kind, text: message,
      ...(attachments.length ? { attachments } : {}),
      ...(chat && Number.isSafeInteger(from.id) ? { id: from.id } : {}),
      ...(chat && from.at > 0 && from.at < 8.64e15 ? { at: from.at } : {}),
      ...(chat && kind === 'you' ? {
        delivery: from.delivery ?? 'delivered',
        ...(from.queued ? { queued: true } : {}),
        ...(from.replyTo ? { replyTo: from.replyTo } : {})
      } : {})
    }
  }
  const rows = recentRows(log, end)
  const shown: PhoneActivity[] = []
  let bytes = 0
  const limit = 115 * 1024 // Room for usage and the relay's encrypted envelope and encoding.
  const sizeOf = (entry: PhoneActivity) => Buffer.byteLength(JSON.stringify(entry)) + 1
  const latest = rows.next().value
  const reserved = queued?.length && latest ? item(latest) : undefined
  const reservedBytes = reserved ? sizeOf(reserved) : 0
  for (const input of queued?.slice(-(CHAT_PAGE_ENTRIES - 1)).reverse() ?? []) {
    const entry = item({ kind: 'you', raw: input.text, from: { ...input, kind: 'you', queued: true, delivery: 'sent' } })
    if (!entry) continue
    const size = sizeOf(entry)
    if (bytes + size + reservedBytes > limit) break
    shown.push(entry)
    bytes += size
  }
  let first: LogEntry | undefined
  let row = latest
  for (; row && shown.length < CHAT_PAGE_ENTRIES; row = rows.next().value) {
    const entry = row === latest && reserved ? reserved : item(row)
    if (!entry) continue
    bytes += sizeOf(entry)
    if (bytes > limit) break
    shown.push(entry)
    first = row.from
  }
  const earlier = first && row ? first.historyBefore ?? historyBoundary(first) :
    continuation ?? (first && more ? first.historyBefore ?? historyBoundary(first) : undefined)
  return { entries: shown.reverse(), earlier }
}

/** Only inspect the already loaded recent log. A preview must not move the
 * page boundary, issue picture handles or take a slot away from a reply. */
function latestPrompt(log: LogEntry[]) {
  const floor = Math.max(0, log.length - 2048)
  for (let index = log.length - 1; index >= floor; index--) {
    const entry = log[index]
    if (entry.kind !== 'you' || entry.queued) continue
    const raw = entry.images?.length ? entry.text.replace(/\[Image #\d+\]\s*/g, '') : entry.text
    const words = splitPictures(raw).words.trim()
    const trimmed = hideSecrets(splitQuote(words)?.reply ?? words).replace(/\s+/g, ' ')
    if (!trimmed) return
    const text = trimmed.length <= PROMPT_PREVIEW_CHARS ? trimmed
      : trimmed.slice(0, PROMPT_PREVIEW_CHARS - 1).replace(/[\uD800-\uDBFF]$/, '') + '…'
    return { text, delivery: entry.delivery ?? 'delivered',
      ...(entry.at > 0 && entry.at < 8.64e15 ? { at: entry.at } : {}) }
  }
}

type BuiltReport = { report: WirePhoneReport; cursor?: ChatCursor & { token: string }; pollTranscript?: true }

export async function phoneReport(source: PhoneReportSources, tasks: TaskView[], query: Exclude<PhoneQuery, { kind: 'session-page' }>, includeQueue = false, accountUsage = false, includeTerminalHistory = false, desktop = false, installed: { runner: string; name: string }[] = [], picture?: (source: PictureSource) => string): Promise<BuiltReport | undefined> {
  if (query.kind === 'usage') {
    if (!accountUsage) return { report: { kind: 'usage', agents: [] } }
    const active = new Map(tasks.map(task => [task.runner, task.agent || task.runner]))
    for (const agent of installed) active.set(agent.runner, agent.name)
    const agents = await Promise.all([...active.entries()].slice(0, 20).map(async ([runner, name]) => ({
      runner: text(runner, 80),
      name: text(name, 80),
      usage: await usage(source, runner, true, undefined, desktop),
    })))
    const shown: typeof agents = []
    let bytes = 0
    for (const agent of agents) {
      if (!agent.runner || !agent.name) continue
      bytes += Buffer.byteLength(JSON.stringify(agent)) + 1
      if (bytes > 160 * 1024) break
      shown.push(agent)
    }
    return { report: { kind: 'usage', agents: shown } }
  }
  const task = tasks.find(item => item.key === query.task)
  if (!task || (!task.mine && !includeTerminalHistory)) return
  const detail = await source.detail(task.key)
  if (detail.task.mine !== task.mine || detail.task.key !== task.key || path.resolve(detail.task.folder) !== path.resolve(task.folder)) return
  // The live log can start with the first message after a handoff. Chat reads the agent's conversation across that handoff.
  const sessionId = detail.task.sessionId ?? detail.task.id
  const session = createHash('sha256').update(sessionId).digest('base64url')
  const older = query.older
  if (older && older.session !== session) return
  const saved = (older ? older.recorded : query.view === 'chat' || !task.mine || task.runner === 'hermes' || !detail.log.length)
    ? source.history(task.key, !!older, sessionId, older?.before).catch(error => {
      if (error instanceof ReportSessionChanged) throw error
      return null
    }) : null
  const [record, measured, model] = await Promise.all([
    saved && query.livePreview && detail.log.some(entry => (entry.kind === 'you' || entry.kind === 'agent') && entry.text.trim())
      ? historyOrPreview(saved) : saved,
    older ? { readings: [], limits: [] } : usage(source, task.runner, accountUsage, sessionId, desktop),
    older ? null : source.model(task.key, sessionId).catch(() => null),
  ])
  const livePreview = record === HISTORY_PENDING
  const history = livePreview ? null : record
  const fromFile = !!older && history?.before === older.before
  const recorded = !!history?.entries.length || !!history?.earlier || fromFile
  const entries = recorded && history ? history.entries : detail.log
  const log = !older && task.mine ? commandsWithApproval(entries, detail.task.pending) : entries
  const boundary = older && !fromFile ? log.findLastIndex(entry => historyBoundary(entry) === older.before) : log.length
  if (older && (older.recorded !== recorded || boundary < 0)) return
  const page = activity(log, boundary, query.view === 'chat', !older && history?.more === true,
    query.longReplies === true, picture, task.mine && !older && query.view === 'chat' ? history?.queued : undefined,
    !older || fromFile ? history?.earlier : undefined)
  const prompt = !older && query.view === 'chat' && page.earlier &&
    !page.entries.some(entry => entry.kind === 'you' && !entry.queued) ? latestPrompt(log) : undefined
  // Hash the rendered rows so edits to a message with the same ID are included in the refresh.
  const cursor = !older && query.since !== undefined
    ? page.entries.map(entry => createHash('sha256').update(JSON.stringify(entry)).digest('base64url')) : undefined
  const recent = cursor && query.cursorToken !== undefined ? { session, recorded, entries: cursor, compact: true as const } : undefined
  const cached = recent && { ...recent, token: chatCursorToken(recent) }
  // A matching token reconstructs the reader's cursor even after the host has evicted it.
  const since = query.since ?? (cached && cached.token === query.cursorToken ? cached : undefined)
  const known = cursor && since?.session === session && since.recorded === recorded
    ? new Map(since.entries.map((entry, index) => [entry, index])) : undefined
  const updates = cursor && known ? page.entries.filter((_entry, index) => !known.has(cursor[index])) : page.entries
  const delta = updates.length < page.entries.length
  const replyCursor = delta && since?.compact && cursor && known ? cursor.map(entry => known.get(entry) ?? entry) : cursor
  const name = text(modelLine(model), 140)
  const pending = !older && task.mine && includeQueue && query.view === 'chat' ? source.queue?.(task.key) : undefined
  const queue = pending && {
    revision: pending.revision,
    canSend: pending.canSend,
    messages: pending.messages.slice(0, 20).map(message => {
      const words = hideSecrets(message.trim())
      return words.length > 320 ? words.slice(0, 319) + '…' : words
    }),
    ...(pending.note ? { note: text(pending.note, 220) } : {})
  }
  const progress = !older && query.view === 'chat' && hasActiveTurn(detail.task) &&
    chatProgress(history?.progress ?? detail.progress ?? '')
  const report: WirePhoneReport = { kind: 'session', task: task.key, activity: updates,
    ...(progress ? { progress } : {}),
    ...(prompt ? { prompt } : {}),
    usage: compactChatUsage(measured, session, query.usageToken), ...(name ? { model: name } : {}),
    ...(livePreview ? { livePreview: true } : {}),
    ...(desktop ? { runner: text(task.runner, 80) } : {}),
    ...(desktop || replyCursor || older ? { history: { session, recorded,
      ...(!livePreview && page.earlier ? { earlier: page.earlier } : {}), ...(older ? { before: older.before } : {}),
      ...(replyCursor ? { cursor: replyCursor } : {}), ...(delta ? { delta: true } : {}), ...(cached ? { token: cached.token } : {}) } } : {}),
    ...(queue ? { queue: query.queueToken && phoneQueueToken(queue) === query.queueToken ? 'unchanged' : queue } : {}) }
  const pollTranscript = !task.mine || (detail.task.screen && detail.task.state === 'working' && !detail.task.turnOver)
  return { report, cursor: cached, ...(pollTranscript ? { pollTranscript: true } : {}) }
}
