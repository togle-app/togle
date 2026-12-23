/** Model adapter. Tool calls can read authorized state or prepare ONE review.
 * Only a separate, authenticated user action can apply a proposal. */
import type { Tool } from '../providers/types'
import type { GeniProposal, GeniStage, GeniPrompt, GeniRequestItem, GeniSession, GeniSnapshot } from '@shared/geni'
import { geniShort, geniTarget, geniWorkerId } from '@shared/geni'
import { GENI_OPERATIONS, isGeniOperation, operationNames, type GeniFields, type GeniOperation } from '@shared/geni-operations'
import type { MeetingClip } from '@shared/geni-media'
import { capacities, fromLocalFields, localFields, suggestedCall } from '@shared/geni-logic'
import { asData, digest, type Check, type GeniWorkspace, type ThreadPage } from './workspace'
import { sessionIndex, sessionList, type MoreSessions } from './session-list'
import { canDraftForGoal } from '@shared/geni-goal'
import { externalUrl } from '@shared/links'
import { requireThat } from './validation'

function readStage(name: GeniOperation): GeniStage {
  if (name.endsWith('.usage') || name === 'agent.reserve') return 'usage'
  switch (GENI_OPERATIONS[name][0]) {
    case 'Agents': case 'Sessions': case 'Message queues': case 'Projects and groups': case 'Files and images': case 'Terminal':
      return 'sessions'
    case 'Agent calls': return 'calls'
    case 'To-do': return 'tasks'
    case 'Calendar and preparation': case 'Meeting': case 'Meeting history': case 'Microphone and recordings': case 'Speakers':
      return 'meetings'
    default: return 'settings'
  }
}

export type NativeReader = (name: GeniOperation, fields: GeniFields) => Promise<unknown>
export type ToolContext = {
  view: GeniSnapshot
  prompt: GeniPrompt
  allowed: GeniSession[]
  phone: boolean
  onRead?: (stage?: GeniStage) => void
  skillReads?: Set<string>
  preferredReads?: string[]
  turns?: string[]
  workspace: Pick<GeniWorkspace, 'thread' | 'sessionUsage'>
  catalog?: MoreSessions
  native?: NativeReader
  prep: (id: string) => string[]
  check: Check
  sources: Set<string>
  proposals: GeniProposal[]
}

const aliases: [RegExp, string[]][] = [
  [/\b(?:remember|forget|preference|preferences|memory|habits?|learn|learning|routines?)\b/i, ['memory.', 'preference.', 'preferences.', 'habit.', 'habits.']],
  [/\b(?:profiles?|sign-ins?|workspaces?)\b/i, ['workspaces.', 'profiles.']],
  [/\b(?:limits?|tokens?|quotas?|allowance|usage|capacity|billing|reserve|budget)\b/i, ['agent.', 'agents.', 'geni.usage', 'geni.reserve', 'ai.status']],
  [/\b(?:schedule|weekday|daily|morning|remind|every|later|tomorrow|jobs?)\b/i, ['schedule.', 'schedules.', 'agentCall.', 'agentCalls.']],
  [/\b(?:worker|offload|delegate|investigate|inbox|mailbox|e-?mail|mail|release|briefing|findings?)\b/i, ['agentCall.', 'agentCalls.', 'agent.reserve', 'agent.usage', 'geni.workers']],
  [/\b(?:ask|tell|send|reply|answer|respond|message|instruct|forward|update)\b/i, ['session.send', 'session.reply', 'session.quote', 'session.choose', 'session.requests']],
  [/\b(?:approve|permission|reject|allow|decline|refuse|answer|decide|grant)\b/i, ['session.decide', 'session.refuse', 'session.choose', 'session.requests', 'session.allowAlways']],
  [/\b(?:queue|queued|steer|outbox|held)\b/i, ['queue.', 'outbox.', 'session.queue']],
  [/\b(?:add|install|edit|remove|restore|sign in|models?|authenticate)\b.*\b(?:agents?|claude|codex|hermes)\b/i, ['agent.', 'agents.']],
  [/\b(?:start|new|launch|create|continue|assign)\b/i, ['session.start', 'agents.', 'assignment.']],
  [/\b(?:folder|group|project|subject|assign|directory)\b/i, ['group.', 'groups.', 'folder.', 'folders.', 'subject.', 'assignment.']],
  [/\b(?:attachment|attach|file|paste|image|screenshot)\b/i, ['attachment.', 'capture.', 'session.files']],
  [/\b(?:terminal|shell)\b/i, ['terminal.']],
  [/\b(?:to-?dos?|checklist|task list)\b/i, ['todo.']],
  [/\b(?:calendar|schedule|invite|meeting|event|prepare|agenda|prep)\b/i, ['event.', 'events.', 'calendar.', 'calendars.', 'prep.']],
  [/\b(?:skill|shortcut|slash)\b/i, ['skill.', 'skills.']],
  [/\b(?:meeting|transcript|record|listen|monitor|suggest|screen|notes)\b/i, ['meeting.']],
  [/\b(?:previous|earlier|past|notes|saved|yesterday|summary|export)\b/i, ['calls.', 'call.']],
  [/\b(?:recordings?|clips?|playback|recorded audio)\b/i, ['call.recordings', 'call.playRecording', 'call.deleteRecording', 'calls.list']],
  [/\b(?:speakers?|voices?|identify)\b/i, ['voice.', 'speaker.', 'calls.list']],
  [/\b(?:devices?|phones?|connect|pair|access|tablet|desktops?|recovery|computer)\b/i, ['device.', 'devices.', 'geni.phones']],
  [/\b(?:account|api|model|sign[ -]?(?:in|out)|connection|provider|subscription)\b/i, ['ai.', 'account.', 'agent.models']],
  [/\b(?:microphone|studio|mic|noise|calibrate|replay)\b/i, ['mic.', 'microphone.', 'recording.', 'plan.']],
  [/\b(?:speech|dictation|pronunciation|vocabulary|transcription|snippet)\b/i, ['speech.', 'dictation.']],
  [/\b(?:settings|shortcut|hotkey|preferences|version|notifications?|window|app)\b/i, ['settings.', 'shortcut.', 'shortcuts.', 'window.', 'app.', 'notice.', 'geni.settings']]
]
const main = [
  'sessions.list', 'session.status', 'session.read', 'session.requests', 'session.open', 'session.send', 'session.reply',
  'session.decide', 'session.stop', 'session.yolo', 'agentCall.create', 'geni.insights', 'agents.list', 'activity.list', 'sessions.page'
]
const phoneReads = new Set(['preferences.list', 'habits.list', 'geni.find', 'geni.status', 'geni.insights', 'geni.usage', 'agent.reserve', 'activity.list',
  'agents.list', 'agent.usage', 'agent.limits', 'todo.list', 'schedules.list', 'schedule.read', 'agentCalls.list', 'agentCall.read',
  'agentCall.findings', 'calendars.list', 'events.list', 'event.read', 'prep.history', 'prep.sources', 'skills.list', 'skill.read'])
const phoneNative = new Set(['schedule.edit', 'workspaces.open', 'memory.open', 'memory.setEnabled', 'memory.clear', 'preference.add',
  'preference.edit', 'preference.forget', 'habit.review', 'habit.ignore', 'habit.forget', 'schedule.setEnabled', 'schedule.remove', 'event.edit', 'event.cancel', 'events.open', 'prep.open', 'prep.create',
  'prep.selectSources', 'calendar.sync', 'skill.create', 'skill.edit', 'skill.delete', 'geni.settings', 'geni.reserve', 'agentCall.seen',
  'agents.open', 'todo.open'])
const phoneChanges = new Set(['agentCall.create', 'schedule.create', 'agentCall.todo', 'event.create', 'todo.add', 'todo.setDone',
  'todo.edit', 'todo.remove', 'todo.link', 'todo.unlink'])
const bound = (name: GeniOperation, key: string) => key === 'version' && name !== 'device.update' || key === 'revision' || key === 'listRevision'
const numeric = (name: GeniOperation, key: string) => key === 'choice' ? name === 'session.choose' :
  ['index', 'since', 'limit', 'offset', 'percent', 'columns', 'rows', 'minutes'].includes(key)
const boolean = new Set(['enabled', 'asks', 'done', 'allow', 'folded', 'paused', 'expanded', 'weekdays'])
const sessionOps = new Set(['session.send', 'session.reply', 'session.choose', 'session.decide', 'session.refuse', 'session.yolo',
  'session.stop', 'session.quote', 'session.open', 'session.start', 'session.status', 'session.read', 'session.changes',
  'session.requests', 'session.questions', 'session.usage', 'sessions.list'])
const meetingScoped = new Set(['geni.find', 'session.status', 'session.read', 'session.requests', 'session.questions', 'session.open',
  'session.send', 'session.reply', 'sessions.list', 'session.changes', 'todo.add', 'prep.history', 'prep.sources', 'prep.selectSources'])

export const phoneReview = (name: string) => isGeniOperation(name) && phoneNative.has(name)

function permitted(ctx: ToolContext, name: GeniOperation): boolean {
  const [area] = GENI_OPERATIONS[name]
  if (ctx.phone && !sessionOps.has(name) && !phoneReads.has(name) && !phoneNative.has(name) && !phoneChanges.has(name)) return false
  if (ctx.prompt.mode === 'meeting' && (ctx.prompt.live || ctx.prompt.after || ctx.prompt.event)) {
    const planning = ctx.prompt.event && !ctx.prompt.live && !ctx.prompt.after && ['event.read', 'event.edit', 'event.cancel'].includes(name)
    if (!ctx.prompt.event && name.startsWith('prep.')) return false
    if (ctx.prompt.after && ['call.recordings', 'call.playRecording', 'call.deleteRecording'].includes(name)) return true
    if (ctx.prompt.live && ['speaker.list', 'voice.rename', 'voice.merge', 'voice.list', 'voice.status'].includes(name)) return true
    if (!planning && !meetingScoped.has(name) && !(area === 'Meeting' && ctx.prompt.live)) return false
  }
  if (!ctx.prompt.live && (name === 'voice.rename' || name === 'voice.merge')) return false
  if (area === 'Meeting' && !ctx.prompt.live && !['meeting.start', 'meeting.state', 'meeting.access', 'meeting.requestAccess', 'meeting.notice', 'meeting.answerNotice'].includes(name)) return false
  return true
}

/** Cut schema cost. The operation registry is complete, but there is no reason
 * to send hundreds of unrelated parameters to answer a single question. */
export function relevantOperations(text: string, ctx: ToolContext, discovery = false): GeniOperation[] {
  const prefixes = aliases.filter(([pattern]) => pattern.test(text)).flatMap(([, names]) => names)
  const words = new Set(text.toLowerCase().match(/[a-z0-9]+/g))
  const score = (key: GeniOperation) => {
    const learned = !discovery && GENI_OPERATIONS[key][1] === 'read' && ctx.preferredReads?.includes(key)
    const base = discovery ? -1 : main.indexOf(key)
    const terms = key.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().split(/[. ]/)
    const verb = terms.at(-1)!
    if (key === 'geni.find') return discovery ? 0 : 100
    return (learned ? 42 : 0) + (base >= 0 ? 12 - base / 3 : 0) + (!discovery && (key === 'session.read' || key === 'sessions.list') ? 14 : 0) +
      terms.filter(w => w.length > 2 && words.has(w)).length * 5 +
      (prefixes.some(prefix => key.startsWith(prefix)) ? 17 : 0) +
      (words.has(verb) && verb.length > 2 ? 6 : 0) + (text.includes(key) ? 60 : 0) +
      GENI_OPERATIONS[key][2].toLowerCase().split(/\W+/).filter(w => w.length > 3 && words.has(w)).length * 4
  }
  return operationNames.filter(name => permitted(ctx, name)).map(name => ({ name, score: score(name) }))
    .filter(row => row.score > 0).sort((a, b) => b.score - a.score).slice(0, 20).map(row => row.name)
}


function resolveSession(ctx: ToolContext, key: string): GeniSession {
  const session = /^S[1-9]\d*$/.test(key) ? ctx.allowed[Number(key.slice(1)) - 1] : ctx.allowed.find(s => s.id === key)
  requireThat(session, 'Select a session from the list.')
  ctx.sources.add(session.id)
  return session
}

function parse(name: GeniOperation, args: Record<string, unknown>): GeniFields {
  requireThat(args && typeof args === 'object' && !Array.isArray(args))
  const allowed = GENI_OPERATIONS[name][3].split(' ').filter(Boolean)
  const fields: GeniFields = {}
  for (const key of Object.keys(args)) requireThat(allowed.includes(key) || allowed.includes(key + '?'), 'Unknown parameter.')
  for (const spec of allowed) {
    const key = spec.replace('?', '')
    const value = args[key]
    if (bound(name, key)) { requireThat(value === undefined); continue }
    if (spec.endsWith('?') && value == null) continue
    if (numeric(name, key)) requireThat(typeof value === 'number' && Number.isSafeInteger(value) && value >= 0)
    else if (boolean.has(key)) requireThat(typeof value === 'boolean')
    else requireThat(typeof value === 'string' && value.trim() && value.length <= 4000 && !value.includes('\0'))
    fields[key] = value as string | number | boolean
  }
  return fields
}

function sanitizeRequest(q: GeniRequestItem, index: number) {
  return { request: 'Q' + (index + 1), kind: q.kind, text: geniShort(asData(q.text), 400), danger: q.danger, choices: q.choices }
}

function findWorker(view: GeniSnapshot, fields: GeniFields) {
  const workers = view.workers.filter(w => w.id === geniWorkerId(String(fields.host), String(fields.runner)) ||
    w.host === fields.host && w.runner === fields.runner)
  requireThat(workers.length === 1, 'Choose one agent from agents_list.')
  return workers[0]
}

type ThreadWindow = { session: string; page: ThreadPage; since?: number }

/** Keep older pages scoped to one model turn. The model sees only H1, H2, ...
 * Each request gets the newest rows that fit, with an explicit continuation. */
async function messages(ctx: ToolContext, session: GeniSession, fields: GeniFields, pages: Map<string, ThreadWindow>) {
  if (session.inbox) return { messages: [{ kind: 'status', at: session.at, text: session.line || session.status }] }
  const previous = fields.before ? pages.get(String(fields.before)) : undefined
  if (fields.before) requireThat(previous?.session === session.id, 'Use the earlier token from this session.')
  const page = previous?.page.rows.length ? previous.page : await ctx.workspace.thread(session, previous?.page.earlier)
  const since = previous?.since ?? (typeof fields.since === 'number' ? fields.since : undefined)
  const messages = []
  let limit = Math.min(12, Math.max(1, Number(fields.limit ?? 8)))
  let space = 3900
  let end = page.rows.length
  let partial = page.partial || undefined
  while (end > 0) {
    const row = page.rows[end - 1]
    if (row.queued || (row.kind !== 'agent' && row.kind !== 'you')) { end--; continue }
    if (since !== undefined && (!row.at || row.at <= since)) {
      if (row.at === undefined) partial = true
      end--
      continue
    }
    const message = { kind: row.kind, at: row.at, text: asData(row.text, 800), clipped: row.text.length > 800 || undefined }
    const size = JSON.stringify(message).length + 1
    if (!limit || messages.length && size > space) break
    messages.unshift(message)
    end--
    limit--
    space -= size
  }
  let earlier: string | undefined
  if (end || page.earlier) {
    earlier = 'H' + (pages.size + 1)
    pages.set(earlier, { session: session.id, page: { ...page, rows: page.rows.slice(0, end) }, since })
  }
  return { earlier, partial, messages }
}

async function read(name: GeniOperation, fields: GeniFields, ctx: ToolContext, pages: Map<string, ThreadWindow>): Promise<unknown> {
  const { view } = ctx
  const id = String(fields.id)
  const run = view.runs.find(row => row.id === id)
  const event = view.events.find(e => e.id === id && (!ctx.prompt.event || ctx.prompt.event === id))
  switch (name) {
    case 'session.status': {
      const s = resolveSession(ctx, id)
      return { ...sessionIndex(ctx, s), line: asData(s.line, 300), lastChanged: s.at, online: s.online,
        canSend: s.send, canStop: s.stop, canChangeYolo: s.yolo?.change }
    }
    case 'session.read':
    case 'session.changes': return messages(ctx, resolveSession(ctx, id), fields, pages)
    case 'session.requests':
    case 'session.questions': return resolveSession(ctx, id).requests.map(sanitizeRequest)
      .filter(q => name !== 'session.questions' || q.kind === 'question')
    case 'session.usage': return ctx.workspace.sessionUsage(resolveSession(ctx, id))
    case 'speaker.list':
      if (ctx.prompt.live) {
        requireThat(fields.callId === 'current' || fields.callId === ctx.prompt.live)
        fields.callId = ctx.prompt.live
        fields.current = true
      } else requireThat(fields.callId !== 'current')
      break
    case 'meeting.agents':
      requireThat(ctx.prompt.live && (fields.callId === ctx.prompt.live || fields.callId === 'current'))
      return ctx.allowed.map(s => sessionIndex(ctx, s))
    case 'meeting.lastShared':
      requireThat(ctx.prompt.live && (fields.callId === ctx.prompt.live || fields.callId === 'current'))
      fields.id = resolveSession(ctx, id).id
      fields.callId = ctx.prompt.live
      break
    case 'activity.list': {
      const session = fields.id && resolveSession(ctx, id)
      return view.activity.filter(r => (!fields.since || r.at > Number(fields.since)) && (!session || r.session === session.id)).slice(0, 16)
        .map(({ at, label, detail }) => ({ at, label, detail }))
    }
    case 'agent.reserve': return view.reserve
    case 'geni.status':
    case 'ai.status': return { host: view.host, assistant: view.assistant, paused: view.paused,
      connection: view.connection.name, model: view.connection.model, online: view.connection.available,
      suggestions: view.presence?.suggestions, active: view.presence?.active.map(w => ({ kind: w.kind, model: w.model })) }
    case 'geni.usage': return view.connection.tokens
    case 'geni.insights': return view.insights.slice(0, 8).map(i => ({ title: i.title, detail: i.detail }))
    case 'schedules.list': return view.schedules.map(j => ({ id: j.id, task: j.call.kind, due: j.due, paused: j.paused, finished: j.finished }))
    case 'schedule.read': {
      const job = view.schedules.find(job => job.id === id)
      return job && { kind: job.call.kind, target: job.call.target, timing: job.call.timing, next: job.due, last: job.last }
    }
    case 'agentCalls.list': return view.runs.slice(0, 20).map(r => ({ id: r.id, title: r.title, agent: r.agent, host: r.host, status: r.status }))
    case 'agentCall.read':
    case 'agentCall.findings': {
      const s = run && ctx.allowed.find(s => s.id === run.session)
      if (s) ctx.sources.add(s.id)
      return run && { title: run.title, status: run.status, result: run.result, stale: run.stale,
        findings: run.findings?.map(({ title, next, sender, urgent, due }) => ({ title, next, sender, urgent, due })) }
    }
    case 'agents.list': return capacities(view).filter(({ worker }) => !fields.host || fields.host === worker.host || fields.host === worker.device)
      .map(({ worker: w, left, metered, limited, automatic }) => ({ host: w.host, runner: w.runner, agent: w.name,
        online: w.online, canStart: w.start, auto: w.auto && automatic, workInbox: w.mailbox, busy: w.busy, left, limited, metered }))
    case 'agent.usage': return findWorker(view, fields).usage
    case 'agent.limits': return findWorker(view, fields).windows
    case 'todo.list': return view.todos.slice(0, 60).map(({ text, line, done, task }) => {
      const linked = task && ctx.allowed.find(s => s.id === task && !s.accountChanged)
      return { id: String(line), text, done, queued: view.checks?.queued.includes(line) || undefined,
        session: linked ? sessionIndex(ctx, linked).id : task ? 'unavailable' : undefined }
    })
    case 'calendars.list': return view.calendars.map(({ id, connected, syncedAt, agent, account, error }) => ({
      id, connected, syncedAt, ...(agent ? { profile:account, readOnly:true, checking:agent.checking,
        through:agent.through, incomplete:!agent.through || !!error } : {})
    }))
    case 'events.list': return view.events.filter(e => !fields.calendar || fields.calendar === e.calendar)
      .map(({ id, title, start, minutes, prepared, calendar }) => ({ id, title, start, minutes, calendar, prepared })).slice(0, 25)
    case 'event.read': return event && { title: event.title, start: event.start, minutes: event.minutes, guests: event.guests.length }
    case 'prep.sources': return event && ctx.allowed.filter(s => event.sources.includes(s.id)).map(s => sessionIndex(ctx, s))
    case 'prep.history': return event && ctx.prep(id)
    case 'preferences.list': return view.memory?.enabled ? view.memory.notes.filter(n => n.area === 'all' || n.area === ctx.prompt.mode)
      .map(({ id, area, text }) => ({ id, area, text })) : []
    case 'habits.list': return view.memory?.enabled ? view.memory.habits.filter(h => !h.muted).slice(0, 12)
      .map(h => ({ id: h.id, pattern: h.title, reason: h.detail, review: h.action?.kind })) : []
    case 'skills.list': return view.skills.map(({ id, name, key }) => ({ id, name, key }))
    case 'skill.read': return view.skills.find(s => s.id === id)
    case 'devices.list': return await ctx.native?.(name, fields) ?? [...new Map([...view.workers, ...view.sessions].map(s =>
      [s.device, { host: s.host, online: s.online }])).values()]
  }
  if (['Sessions', 'Message queues', 'Terminal', 'Files and images'].includes(GENI_OPERATIONS[name][0]) && fields.id) {
    const target = resolveSession(ctx, id)
    if (target.inbox) return
    fields.id = target.id
  }
  if (ctx.phone) return undefined
  return ctx.native?.(name, fields)
}

/** Resolve the date in the selected desktop's zone even from a travelling phone.
 * An omitted date means the next occurrence of the requested local time. */
function scheduledTime(view: GeniSnapshot, fields: GeniFields, previous?: number): number {
  const start = previous ?? Math.ceil((view.now + 600_000) / 900_000) * 900_000
  if (!fields.day && !fields.time) return start
  const local = localFields(previous ?? (fields.time ? view.now : start), view.zone)
  const time = String(fields.time ?? local.time)
  let when = fromLocalFields(String(fields.day ?? local.day), time, view.zone)
  if (!fields.day && !previous && when <= view.now) {
    const tomorrow = new Date(Date.parse(local.day + 'T00:00:00Z') + 86_400_000).toISOString().slice(0, 10)
    when = fromLocalFields(tomorrow, time, view.zone)
  }
  requireThat(Number.isFinite(when) && when > 0 && when < Date.UTC(2200, 0, 1), 'Choose a valid local date and time.')
  return when
}

function stage(name: GeniOperation, f: GeniFields, ctx: ToolContext): GeniProposal {
  const { view } = ctx
  const id = String(f.id)
  const text = String(f.text || '')
  if (ctx.prompt.event && (name.startsWith('event.') || name.startsWith('prep.'))) requireThat(ctx.prompt.event === f.id)
  if (name === 'assignment.send' || sessionOps.has(name) && name !== 'session.start') {
    const s = resolveSession(ctx, id)
    const target = geniTarget(s)
    const request = !f.request && name === 'session.decide' && s.requests.length === 1 ? s.requests[0] :
      s.requests.find((q, i) => q.id === f.request || 'Q' + (i + 1) === f.request)
    switch (name) {
      case 'session.open': return { kind: 'open', id: s.id }
      case 'assignment.send':
      case 'session.send':
      case 'session.quote':
        requireThat(s.send, 'Open this session on its host to send a message.')
        if (ctx.prompt.intent === 'goal') requireThat(canDraftForGoal(s) && text.trim() &&
          !ctx.proposals.some(p => p.kind === 'session' && p.decision.id === s.id))
        return { kind: 'session', decision: { ...target, action: 'send', text, quote: f.message ? String(f.message) : undefined,
          ...(ctx.prompt.intent === 'goal' ? { goalId: ctx.prompt.goalId } : {}) } }
      case 'session.reply':
        requireThat(request?.canAnswer)
        return { kind: 'session', decision: { ...target, action: 'reply', request: request.id, text } }
      case 'session.choose':
        requireThat(request?.choices?.[Number(f.choice)])
        return { kind: 'session', decision: { ...target, action: 'choose', request: request.id, choice: Number(f.choice) } }
      case 'session.refuse':
      case 'session.decide':
        requireThat(request && request.kind !== 'question' && (f.allow ? request.canDecide : request.canRefuse))
        return { kind: 'session', decision: { ...target, action: 'decide', request: request.id, allow: f.allow === true } }
      case 'session.yolo':
        requireThat(s.yolo?.change && f.enabled !== s.yolo.enabled)
        return { kind: 'session', decision: { ...target, action: 'yolo', enabled: f.enabled === true } }
      case 'session.stop':
        requireThat(s.stop)
        return { kind: 'session', decision: { ...target, action: 'stop' } }
    }
  }
  if (name === 'session.start') {
    const worker = findWorker(view, f)
    requireThat(!ctx.phone || worker.start, 'Choose a folder in Geni settings before delegating.')
    if (worker.start && !worker.mailbox && !worker.teamOnly && !f.asks && !f.group && !f.fileRef && !f.callId && !f.todo && !f.title && (!f.project || worker.folder === f.project || f.project === 'default'))
      return { kind: 'call', call: { kind: 'custom', target: worker.id, folder: worker.folder, timing: 'now', instructions: text, sources: [] } }
  }
  if (name === 'session.start' && ctx.phone) throw new Error('Open the assignment on its desktop.')
  if (name === 'preference.add') requireThat(text.length > 0 && text.length <= 240)
  if (name === 'preference.edit' || name === 'preference.forget') {
    const current = view.memory?.notes.find(n => n.id === id && (n.area === ctx.prompt.mode || n.area === 'all'))
    requireThat(current && view.memory?.enabled)
    f.revision = current.version
  }
  if (name.startsWith('habit.')) requireThat(view.memory?.enabled && view.memory.habits.some(h => h.id === id && !h.muted))
  if (name === 'schedule.edit') {
    const job = view.schedules.find(j => j.id === id)
    requireThat(job && !job.finished)
    f.when = scheduledTime(view, f, job.due)
    requireThat(Number(f.when) > view.now, 'Choose a future time.')
  }
  if (name === 'agentCall.create' || name === 'schedule.create') {
    const kind = f.kind ?? (text ? 'custom' : 'release')
    requireThat(kind === 'release' || kind === 'custom' || kind === 'inbox')
    requireThat(!text || kind === 'custom')
    const sources = f.sources ? String(f.sources).split(/[,\s]+/).filter(Boolean).map(key => resolveSession(ctx, key).id) :
      ctx.allowed.filter(s => ctx.sources.has(s.id)).map(s => s.id)
    requireThat(!f.sources || kind === 'release' && sources.length <= 12)
    const call = suggestedCall(kind, view, [...new Set(sources)].slice(0, 12), text)
    if (f.host || f.runner) {
      const worker = findWorker(view, f)
      requireThat(worker.start && !worker.teamOnly && (kind === 'inbox') === !!worker.mailbox)
      call.target = worker.id
      call.folder = worker.folder
      delete call.candidates
    }
    if (name === 'schedule.create') {
      call.timing = f.weekdays ? 'weekdays' : 'once'
      call.when = scheduledTime(view, f)
    }
    return { kind: 'call', call }
  }
  if (name === 'event.create' || name === 'event.edit' || name === 'prep.create') {
    const event = name === 'event.edit' ? view.events.find(e => e.id === id) : undefined
    requireThat(name !== 'event.edit' || event && !event.readOnly)
    const guests = f.guests ? String(f.guests).split(/[,\s;]+/).filter(Boolean) : event?.guests || []
    const calendar = f.calendar ?? event?.calendar ?? (guests.length ? view.calendars.find(item => item.connected && !item.agent)?.id : 'local')
    requireThat(calendar === 'google' || calendar === 'outlook' || calendar === 'local' && !guests.length)
    requireThat(guests.length <= 50 && guests.every(g => /^[^\s@<>,]+@[^\s@<>,]+\.[^\s@<>,]+$/.test(g)))
    const title = String(f.title || event?.title || '')
    const minutes = Number(f.minutes ?? event?.minutes ?? view.memory?.defaultMeeting?.minutes ?? 30)
    requireThat(title.length <= 160 && minutes >= 5 && minutes <= 1440)
    const dated = name === 'event.create' || event?.start || f.day || f.time
    const start = dated ? scheduledTime(view, f, event?.start) : undefined
    return { kind: 'meeting', id: event?.id, version: event?.version, draft: { title, minutes, guests, calendar, start } }
  }
  if (name === 'todo.add') return { kind: 'todo', change: { action: 'add', text } }
  if (name === 'agentCall.todo') {
    const finding = view.runs.find(r => r.id === id)?.findings?.[Number(f.index)]
    requireThat(finding)
    return { kind: 'todo', change: { action: 'add', text: finding.title + ' · ' + finding.next } }
  }
  if (name.startsWith('todo.') && f.id !== undefined) {
    const row = view.todos.find(t => String(t.line) === id)
    requireThat(row)
    const ref = { line: row.line, text: row.text }
    if (name === 'todo.setDone') return { kind: 'todo', change: { action: 'done', ref, done: f.done === true } }
    if (name === 'todo.edit') return { kind: 'todo', change: { action: 'edit', ref, text } }
    if (name === 'todo.remove') return { kind: 'todo', change: { action: 'remove', ref } }
    if (name === 'todo.link' || name === 'todo.unlink') return { kind: 'todo',
      change: { action: 'link', ref, task: name === 'todo.link' ? resolveSession(ctx, String(f.session)).id : null } }
  }
  const area = GENI_OPERATIONS[name][0]
  if (name === 'app.openLink') {
    const url = externalUrl(f.link)
    // Neither model-generated links nor URLs from agent reports may be
    // promoted to a browser action. The user must supply the exact URL.
    requireThat(url && url.startsWith('https://') && ctx.prompt.text.match(/https:\/\/[^\s<>"']+/gi)
      ?.some(text => externalUrl(text) === url))
    f.link = url
  }
  if (name === 'voice.rename' || name === 'voice.merge') {
    requireThat(ctx.prompt.live)
    f.callId = ctx.prompt.live
  }
  if (name === 'meeting.mark') {
    const turns = ctx.turns ?? []
    const requested = String(f.turn)
    const turn = /^(latest|last|current)$/i.test(requested) ? turns.at(-1) :
      /^T[1-9]\d*$/.test(requested) ? turns[Number(requested.slice(1)) - 1] : turns.find(id => id === requested)
    requireThat(ctx.prompt.live && turn)
    f.turn = turn
  }
  if (name === 'meeting.link') {
    // A session outside the chosen meeting context cannot be read by the
    // model. Carry only a search term to the user's local session picker.
    requireThat(ctx.prompt.live)
    return { kind: 'native', operation: name, fields: { id, callId: ctx.prompt.live } }
  }
  if (name === 'session.unsubscribe') f.id = String(f.subscription)
  if (f.id && (['Sessions', 'Message queues', 'Terminal', 'Files and images', 'Meeting', 'Meeting history'].includes(area) ||
      name === 'group.place' || name === 'group.reset')) {
    const session = resolveSession(ctx, String(f.id))
    f.id = session.id
    f.version = session.version
    if (f.request) {
      const q = session.requests.find((q, i) => 'Q' + (i + 1) === f.request || q.id === f.request)
      requireThat(q && q.kind !== 'question' && !q.danger)
      f.request = q.id
    }
  }
  if (f.id && (name.startsWith('event.') || name.startsWith('prep.') || name.startsWith('schedule.') || name.startsWith('skill.'))) {
    const collection = name.startsWith('schedule.') ? view.schedules : name.startsWith('skill.') ? view.skills : view.events
    const current = collection.find(item => item.id === id)
    requireThat(current)
    f.revision = current.version
  }
  return { kind: 'native', operation: name, fields: f }
}

export function makeTools(ctx: ToolContext, names = relevantOperations(ctx.prompt.text, ctx)): Tool[] {
  const pages = new Map<string, ThreadWindow>()
  const list = sessionList(ctx)
  // A turn may refer to a saved clip by a short token. The native control
  // resolves the ID again after user review. Audio bytes stay on this PC.
  const recordings = new Map<string, { id: string; call: string }>()
  const clips = async (fields: GeniFields) => {
    if (ctx.prompt.after) {
      requireThat(!fields.callId || fields.callId === 'current' || fields.callId === ctx.prompt.after)
      fields.callId = ctx.prompt.after
    }
    const all = await ctx.native?.('call.recordings', fields) as MeetingClip[] | undefined
    if (!Array.isArray(all)) return
    const matches = all.filter(row => !fields.callId || row.call === fields.callId)
    const offset = Number(fields.offset ?? 0)
    const items = matches.slice(offset, offset + 12).map(row => {
      const recording = 'R' + (recordings.size + 1)
      recordings.set(recording, { id: row.id, call: row.call })
      return { recording, title: geniShort(row.title, 120), at: row.at, seconds: Math.ceil(row.duration / 1000) }
    })
    return { items, next: offset + items.length < matches.length ? offset + items.length : undefined }
  }
  let remaining = 14_000
  let requests = 0
  const tools: Tool[] = []
  const add = (names: GeniOperation[]) => {
    const added: string[] = []
    for (const name of names) {
      if (!permitted(ctx, name)) continue
      const id = name.replaceAll('.', '_')
      if (tools.some(t => t.name === id)) continue
      tools.push(define(name))
      added.push(id)
    }
    return added
  }
  const define = (name: GeniOperation): Tool => {
    const [, effect, title, spec] = GENI_OPERATIONS[name]
    const fields = spec.split(' ').filter(Boolean).filter(field => !bound(name, field.replace('?', '')))
    const properties = Object.fromEntries(fields.map(field => {
      const key = field.replace('?', '')
      return [key, { type: numeric(name, key) ? 'integer' : boolean.has(key) ? 'boolean' : 'string' }]
    }))
    return {
      name: name.replaceAll('.', '_'),
      description: (effect === 'read' ? '' : 'Propose for user review only. ') + title +
        (name === 'agentCall.create' || name === 'schedule.create' ? '. kind is release (sources = comma-separated S IDs), inbox or custom (text required). Specify host and runner together to choose a worker.' : '') +
        (name === 'event.create' || name === 'event.edit' ? '. Guests are comma-separated addresses. Calendar is local, google or outlook.' : '') +
        (fields.includes('day?') ? '. Optional day YYYY-MM-DD and time HH:mm in the desktop time zone.' : '') +
        (name === 'meeting.agents' || name === 'meeting.lastShared' ? '. callId is current.' : '') +
        (name === 'speaker.list' && ctx.prompt.live ? '. callId is current.' : '') +
        (name.startsWith('speaker.') && name !== 'speaker.list' || name === 'voice.rename' || name === 'voice.merge' ? '. Use IDs from speaker_list.' : '') +
        (name === 'voice.forget' ? '. Use the identity from voice_list.' : '') +
        (name === 'meeting.link' ? '. Supply a session title or agent from the request as id, or "choose". Opens a private picker. Does not grant access.' : '') +
        (name === 'meeting.follow' ? '. Use current for the detected meeting, or the app from meeting_notice.' : '') +
        (name === 'meeting.mark' ? '. turn is latest or the T number shown in the transcript.' : '') +
        (name === 'sessions.list' ? '. Search words in titles, projects, agents and devices using query. Pass next as cursor alone for more matches.' : '') +
        (name === 'sessions.page' ? '. Use one older host and cursor from sessions_list to fetch earlier matches from that remote desktop.' : '') +
        (name === 'session.read' ? '. Pass the earlier token as before to read preceding messages in this session.' : '') +
        (name === 'session.changes' || name === 'activity.list' ? '. since is Unix time in milliseconds. Use session_read with any earlier token to continue.' : '') +
        (name === 'app.openLink' ? '. Only an exact HTTPS URL in the user request.' : '') +
        (name === 'settings.read' ? '. Field is provider, hotkeys, appearance, tasks, meetings, dictation, assist, microphone, transcription, window, updates or a field such as tasks.view.' : '') +
        (name === 'settings.set' ? '. Use appearance.theme (system, light, dark), tasks.view (session, cards), or true/false for tasks.notices, tasks.finished, tasks.notificationPreviews, tasks.sortBySubject, meetings.notice, meetings.confirmNames, dictation.polish or dictation.showBar.' : '') +
        (name === 'session.unsubscribe' ? '. subscription is the session ID.' : '') +
        (name === 'call.recordings' ? '. Only metadata, newest first. Use next as offset. Omit callId for all accessible clips.' : '') +
        (name === 'call.playRecording' || name === 'call.deleteRecording' ? '. Use a recording token from call_recordings.' : '') +
        (name === 'call.acceptTodo' || name === 'call.dismissTodo' ? '. offer is the exact suggested text from call_offers.' : '') +
        (name === 'device.update' ? '. Use the version from device_capabilities and mode now or when-idle.' : '') +
        (name === 'folder.create' || name === 'folders.list' ? '. parent is a shared relative path. Use . for the root.' : '') +
        (name === 'session.choose' ? '. choice is zero-based.' : ''),
      parameters: { type: 'object', properties, required: fields.filter(field => !field.endsWith('?')), additionalProperties: false },
      timeoutMs: 16_000,
      run: async (args: Record<string, unknown>) => {
        ctx.check()
        if (++requests > 15 || remaining < 80) return 'Read limit reached. Answer with the evidence you have.'
        try {
          const f = parse(name, args)
          if (name === 'geni.find') {
            const keys = String(f.query).trim()
            if (keys.length > 120) return 'Use a few keywords.'
            const matches = relevantOperations(keys, ctx, true).slice(0, 8)
            if (!matches.length) return 'No matching operation is available here.'
            const added = add(matches.slice(0, Math.max(0, 36 - tools.length)))
            return added.length ? 'Now available: ' + added.join(', ') : 'Use the operations already listed.'
          }
          if (effect === 'read') {
            ctx.onRead?.(readStage(name))
            let result: unknown
            try {
              result = name === 'sessions.list' || name === 'sessions.page' ? await list(name, f, remaining) :
                name === 'call.recordings' ? await clips(f) : await read(name, f, ctx, pages)
            } finally { ctx.onRead?.() }
            ctx.check()
            if (result === undefined || result === null) return 'Unavailable in this context. Ask the user to review it in Togle.'
            ctx.skillReads?.add(name)
            const raw = JSON.stringify(result)
            const output = asData(raw, Math.min(4500, remaining))
            remaining -= output.length
            return output + (raw.length > output.length ? ' [truncated]' : '')
          }
          if (ctx.proposals.length >= 5) return 'A user must review the existing suggestions first.'
          if (name === 'call.playRecording' || name === 'call.deleteRecording') {
            const clip = recordings.get(String(f.recording))
            requireThat(clip)
            f.recording = clip.id
            f.callId = clip.call
          }
          const suggestion = stage(name, f, ctx)
          if (!ctx.proposals.some(item => digest(item) === digest(suggestion))) ctx.proposals.push(suggestion)
          return 'Proposed for review. Nothing was executed. Do not say that it was done.'
        } catch {
          return 'That operation is unavailable or its inputs changed. Read the relevant list or ask for clarification.'
        }
      }
    }
  }
  add(names)
  return tools
}
