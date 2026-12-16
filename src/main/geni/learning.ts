import { geniJobTitle, geniShort, geniWorkerName, type GeniCall, type GeniEvent, type GeniMessage, type GeniPrompt, type GeniSnapshot } from '@shared/geni'
import type { GeniHabit, GeniMemory, GeniPreference, MemoryChange } from '@shared/geni-memory'
import { fromLocalFields, inboxIntent, localFields, routeCall, reviewedCall } from '@shared/geni-logic'
import { requireThat } from './validation'
import { digest, newId } from './workspace'
import type { GeniData, RunRecord } from './store'

/** Small, inspectable, deterministic observations. No model calls, snippets
 * from other people, screenshots, transcripts or mailbox contents here. */
type Pattern =
  | { kind: 'call'; task: 'release' | 'inbox' | 'custom'; instruction?: string; worker: string; scope: string; sources: string[] }
  | { kind: 'request'; fingerprint: string; template?: true }
  | { kind: 'skill'; skill: string; version: number; mode: GeniPrompt['mode'] }
  | { kind: 'focus'; project: string }
  | { kind: 'suggestions' }
  | { kind: 'style'; mode: GeniPrompt['mode']; aspect: 'length' | 'layout'; skill?: string; version?: number }
  | { kind: 'duration' }
  | { kind: 'sources' | 'setup'; series: string }
type Sample = {
  style?: keyof typeof styles
  reads?: string[]
  worker?: string
  scope?: string
  at: number
  key: string
  sources?: string[]
  calendar?: GeniEvent['calendar']
  minutes?: number
  replies?: boolean
  screen?: string
}
type PatternRow = Pattern & { id: string; samples: Sample[]; muted?: boolean; reviewedAt?: number }
export type Learning = { enabled: boolean; notes: GeniPreference[]; rows: PatternRow[]; since: number }
const DAY = 86_400_000
const normalize = (text: string) => text.trim().replace(/\s+/g, ' ').toLowerCase()
const blank = (since = 0): Learning => ({ enabled: true, notes: [], rows: [], since })
const book = (data: GeniData, account: string): Learning => (data.learning ??= {})[account] ??= blank()
const seriesOf = (e: GeniEvent) => digest(normalize(e.title), e.calendar, e.guests.map(normalize).sort())
const recent = (row: PatternRow, now: number) => row.samples.filter(s => now - s.at < 90 * DAY)
const privateText = /https?:\/\/|@|(?:sk-|gh[pousr]_|eyJ)[a-z0-9_-]{10,}|\b(?:pass(?:word|code)|secret|access[-_ ]?token|api[-_ ]?key)\b|[a-z0-9+/=_-]{40}/i

/** Purge on start and periodically, including when no new choices are made. */
export function hasExpiredMemory(data: GeniData, now: number): boolean {
  return Object.values(data.learning ?? {}).some(m => m.rows.some(r => recent(r, now).length !== r.samples.length))
}
export function pruneMemory(data: GeniData, now: number) {
  for (const memory of Object.values(data.learning ?? {})) {
    for (const row of memory.rows) row.samples = recent(row, now)
    memory.rows = memory.rows.filter(r => r.samples.length)
  }
}

function observe(data: GeniData, account: string, pattern: Pattern, sample: Sample): void {
  if (!account || data.pausedAt || !data.enabled) return
  const memory = book(data, account)
  if (!memory.enabled || sample.at < memory.since) return
  const id = digest(pattern)
  const old = memory.rows.find(r => r.id === id)
  if (old?.muted) return
  const samples = (old ? recent(old, sample.at) : []).filter(s => s.key !== sample.key)
  const row = { ...pattern, id, reviewedAt: old?.reviewedAt, samples: [sample, ...samples].sort((a, b) => b.at - a.at).slice(0, 12) }
  memory.rows = [row, ...memory.rows.filter(r => r.id !== id && recent(r, sample.at).length)].slice(0, 64)
}

// Only complete, short report requests can be reused. A title truncated
// for the activity feed, a multiline task, or a scheduled run never qualifies.
function report(text: string) {
  return !!text && text.length <= 100 && !privateText.test(text) && !inboxIntent(text) &&
    /^(?:please )?(?:summari[sz]e|review|check|compare|list|report|identify|explain|show|analyse|analyze)\b/i.test(text) &&
    !/\b(?:send|submit|post|publish|reply|archive|deploy|delete|remove|write|install|update|edit|change|merge|fix|commit|push|buy|pay|approve|create|run|execute|build|restart|stop|cancel|modify)\b|[\n;]|&&|\|\|/i.test(text)
}

function matches(call: GeniCall, row: Extract<Pattern, { kind: 'call' }>) {
  return call.kind === row.task && (!row.instruction || digest(call.instructions?.trim()) === row.instruction) &&
    (call.target === row.worker || call.candidates?.includes(row.worker)) && digest([...call.sources].sort()) === digest(row.sources)
}

/** A deliberate schedule change has more weight than a previous habit.
 * Require fresh evidence before offering to change or recreate it. */
export function scheduleReviewed(data: GeniData, account: string | undefined, call: GeniCall, now: number) {
  if (!account || call.team) return
  for (const row of data.learning?.[account]?.rows ?? []) {
    if (row.kind === 'call' && matches(call, row)) row.reviewedAt = now
  }
}

export function learnRun(data: GeniData, run: RunRecord, now: number) {
  const { account, scope } = run
  if (!account || !scope || run.job || run.stale || run.status !== 'done' ||
    run.kind === 'inbox' && !run.findings || now - run.at > 12 * 3_600_000) return
  if (run.kind === 'custom' && (!run.completeTitle || !report(run.title))) return
  observe(data, account, { kind: 'call', task: run.kind,
    ...(run.kind === 'custom' ? { instruction: digest(run.title) } : {}), worker: run.worker, scope, sources: [...run.sources].sort() },
    { at: run.at, key: digest(run.id) })
}

/** Adapt the discovery shortlist, never execute a stored call. Requiring
 * two consecutive matches avoids pinning a one-off investigation. */
export function preferredReads(data: GeniData, account: string, prompt: GeniPrompt, at: number): string[] {
  const memory = data.learning?.[account]
  if (!memory?.enabled || !prompt.skill || prompt.live || prompt.after || data.pausedAt || !data.enabled) return []
  const skill = data.skills.find(s => s.id === prompt.skill)
  if (!skill) return []
  const row = memory.rows.find(item => item.kind === 'skill' && !item.muted && item.skill === skill.id &&
    item.mode === prompt.mode && item.version === skill.version)
  if (!row) return []
  const [latest, previous] = recent(row, at)
  return latest?.reads?.filter(name => previous?.reads?.includes(name)).slice(0, 6) ?? []
}

// Closed vocabulary. Only direct corrections from the user enter this
// classifier. Never infer preferences from agent output or meeting speech.
const styles = {
  short: 'Use brief answers.',
  detailed: 'Give more detail in explanations.',
  bullets: 'Use bullet points for summaries.',
  prose: 'Write in short paragraphs instead of lists.'
}
function correction(text: string): keyof typeof styles | undefined {
  const words = text.replace(/[.?!]+$/, '').replace(/^please[ ,]+|[ ,]+please$/g, '')
    .replace(/^(?:can|could|would) you (?:please )?/, '')
  if (/^(?:shorter|more concise|too (?:long|verbose)|(?:make|keep) (?:this|it|that|your answers?|your replies|the summary) (?:short(?:er)?|brief|(?:more )?concise))$/.test(words)) return 'short'
  if (/^(?:more detail(?:s)?|too (?:brief|short)|(?:add|give me|include) more details?|(?:make (?:this|it|that) more detailed|explain (?:that|it|this) in more detail))$/.test(words)) return 'detailed'
  if (/^(?:use |as |in |put (?:that|it) in )?bullet(?: point)?s$/.test(words)) return 'bullets'
  if (/^(?:(?:no|avoid) bullet(?: point)?s|(?:use|write in) (?:short )?paragraphs)$/.test(words)) return 'prose'
}
export function dismissedSuggestion(data: GeniData, account: string, id: string, at: number) {
  if (data.observation?.insight?.id !== id || data.proactiveAccount !== account || data.dismissed.includes(id)) return
  observe(data, account, { kind: 'suggestions' }, { at, key: digest(id) })
}

/** A single trailing quoted name in a short read-only request is a
 * candidate slot. Do not learn arbitrary argument boundaries or persist
 * the name. Values must still be present in the user's own conversation. */
function requestSlot(text: string) {
  if (!report(text) || /[\r\n{}]/.test(text)) return
  const match = /^([^"'‘’“”]{12,}?)\s+(?:"([^"]+)"|'([^']+)'|“([^”]+)”|‘([^’]+)’)[.?!]?$/.exec(text)
  if (!match) return
  const value = (match[2] ?? match[3] ?? match[4] ?? match[5]).trim()
  if (!/^[\p{L}\p{N}][\p{L}\p{N} ._-]{1,59}$/u.test(value)) return
  return { template: match[1].trim() + ' {input}', value: normalize(value) }
}

export function learnRequest(data: GeniData, account: string, prompt: GeniPrompt, at: number,
  reads?: Set<string>, skillVersion?: number, history: readonly GeniMessage[] = []) {
  if (prompt.turn || prompt.image || prompt.live || prompt.after) return
  const sample = { key: digest(prompt.id), at }
  if (prompt.skill) {
    const skill = data.skills.find(s => s.id === prompt.skill && s.version === skillVersion)
    if (skill) observe(data, account, { kind: 'skill', skill: skill.id, version: skill.version, mode: prompt.mode },
      { ...sample, reads: [...reads ?? []].slice(0, 12) })
    return
  }
  const text = normalize(prompt.text)
  const style = !prompt.session && !prompt.intent && correction(text)
  if (style) {
    const aspect = style === 'short' || style === 'detailed' ? 'length' : 'layout'
    // Two corrections to one answer are one signal. Keep corrections to a
    // shortcut with that shortcut, even if the next request uses another.
    const previous = history.slice().reverse().find(item => item.role === 'user' && !correction(normalize(item.text)))
    if (previous && previous.text.trim().startsWith('/')) {
      if (at - previous.at > 10 * 60_000) return
      const key = digest(previous.id)
      const run = data.learning?.[account]?.rows.find(row => row.kind === 'skill' && !row.muted &&
        row.mode === prompt.mode && row.samples.some(s => s.key === key))
      if (run?.kind !== 'skill' || !data.skills.some(s => s.id === run.skill && s.version === run.version)) return
      observe(data, account, { kind: 'style', aspect, mode: prompt.mode, skill: run.skill, version: run.version },
        { key, at, style })
    } else observe(data, account, { kind: 'style', aspect, mode: prompt.mode }, { ...sample, style })
    return
  }
  if (prompt.mode !== 'agents' || prompt.session || prompt.intent || text.startsWith('/') || text.length < 16 ||
    text.length > 300 || privateText.test(text) || /^get updates\b/.test(text)) return
  // Only the fingerprint is a signal. A draft must resolve to a user
  // request still in this account's chat. Clearing chat removes the draft.
  const slot = requestSlot(prompt.text.trim())
  observe(data, account, slot ?
    { kind: 'request', fingerprint: digest(normalize(slot.template)), template: true } :
    { kind: 'request', fingerprint: digest(text) }, sample)
}

export function learnFocus(data: GeniData, account: string, project: string, session: string, at: number, choice?: { id: string; scope?: string }) {
  const key = digest(session, Math.floor(at / 3_600_000))
  const existing = data.learning?.[account]?.rows.find(r => r.kind === 'focus' && r.project === project)?.samples.find(s => s.key === key)
  observe(data, account, { kind: 'focus', project }, { key, at, worker: choice?.id ?? existing?.worker, scope: choice?.scope ?? existing?.scope })
}
export function learnMeeting(data: GeniData, account: string, e: GeniEvent, at: number, field: 'sources' | 'duration') {
  const key = digest(e.id)
  if (field === 'duration') {
    if (e.start) observe(data, account, { kind: 'duration' }, { key, at, minutes: e.minutes, calendar: e.calendar })
  } else observe(data, account, { kind: 'sources', series: seriesOf(e) }, { key, at, sources: e.sources.slice() })
}
export function learnSetup(data: GeniData, account: string, call: string, at: number, replies: boolean, screen?: string) {
  const event = data.events.find(e => e.call === call)
  observe(data, account, { kind: 'setup', series: event ? seriesOf(event) : 'quick' },
    { key: digest(call), at, replies, screen })
}

/** New choices supersede old defaults promptly. One correction suspends
 * an old preselection until two consecutive choices agree again. */
function repeated<T>(samples: Sample[], read: (s: Sample) => T): T | undefined {
  if (samples.length < 2) return
  const first = read(samples[0])
  return JSON.stringify(first) === JSON.stringify(read(samples[1])) ? first : undefined
}

// Three separate weekdays near the same local time. Only recent days
// count. Replaying a receipt, a weekend, or a timer cannot form a routine.
function weekdayRoutine(samples: Sample[], view: GeniSnapshot) {
  const days = new Map<string, number>()
  for (const s of samples) {
    if (view.now - s.at > 21 * DAY) continue
    const { day, time } = localFields(s.at, view.zone)
    const dayOfWeek = new Date(day).getUTCDay()
    if (dayOfWeek === 0 || dayOfWeek === 6 || days.has(day)) continue
    days.set(day, Number(time.slice(0, 2)) * 60 + Number(time.slice(3)))
  }
  const times = [...days.values()].slice(0, 5)
  if (times.length < 3) return
  const same = times.filter(t => Math.abs(t - times[0]) <= 45).sort((a, b) => a - b)
  if (same.length < 3 || same.length < times.length * 0.6) return
  const minutes = Math.min(1435, Math.round(same[Math.floor(same.length / 2)] / 5) * 5)
  const time = new Date(minutes * 60_000).toISOString().slice(11, 16)
  const day = Date.parse(localFields(view.now, view.zone).day)
  for (let offset = 0; offset < 8; ++offset) {
    const date = new Date(day + offset * DAY)
    if ([0, 6].includes(date.getUTCDay())) continue
    const when = fromLocalFields(date.toISOString().slice(0, 10), time, view.zone)
    if (when > view.now + 300_000) return { when, time, count: same.length }
  }
}

export function memoryView(data: GeniData, account: string, view: GeniSnapshot, phone = false, requestedSkill?: string): GeniMemory {
  const stored = data.learning?.[account] ?? blank()
  const result: GeniMemory = { enabled: stored.enabled, notes: stored.notes, habits: [], meetings: {}, favoriteSkills: [], priorities: [] }
  if (!view.enabled || view.paused) return { ...result, notes: [] }
  const hints = new Map<string, { mode: GeniPrompt['mode']; scoped: boolean; style?: keyof typeof styles }>()
  const events = new Map<string, GeniEvent[]>()
  for (const event of view.events) {
    const key = seriesOf(event)
    const series = events.get(key) ?? []
    series.push(event)
    events.set(key, series)
  }
  const requests = new Map<string, string>()
  for (const m of data.chats[account + '/agents'] ?? []) if (m.role === 'user') requests.set(digest(m.id), m.text.trim())
  const hasSource = (id: string) => view.sessions.some(s => s.id === id && !s.inbox && s.online && s.read)
  for (const row of stored.rows) {
    const samples = recent(row, view.now)
    const count = samples.length
    if (!count) continue
    const active = !row.muted && stored.enabled
    const at = samples[0].at
    const show = (title: string, detail: string, action?: GeniHabit['action']) => {
      result.habits.push({ id: row.id, title, detail, count, at, muted: row.muted, action: active ? action : undefined })
    }
    switch (row.kind) {
      case 'suggestions': {
        const recentDismissals = samples.filter(s => view.now - s.at < 7 * DAY)
        const quieter = recentDismissals.length >= 3
        if (active && quieter) result.quietSuggestions = true
        show('AI suggestions', quieter ?
          'You dismissed three suggestions this week. Geni checks for optional AI suggestions at most once an hour. Decisions and blockers still appear right away.' :
          'Geni spaces out optional AI suggestions after three dismissals in seven days.')
        break
      }
      case 'style': {
        const style = repeated(samples, s => s.style)
        const skill = row.skill && view.skills.find(s => s.id === row.skill && s.version === row.version)
        if (row.skill && !skill) break
        const key = row.mode + '/' + row.aspect
        if (active && (row.skill ? row.skill === requestedSkill : !hints.get(key)?.scoped))
          hints.set(key, { mode: row.mode, scoped: !!row.skill, style })
        const area = row.mode === 'agents' ? 'Agent updates' : 'Meeting help'
        show((skill ? '/' + skill.key + ' · ' : '') + area + (row.aspect === 'length' ? ' · Answer length' : ' · Format'),
          style ? styles[style] + ' You asked for this twice.' : 'Geni waits for two matching corrections before adapting.')
        break
      }
      case 'duration': {
        const minutes = repeated(samples, s => s.minutes)
        const calendar = repeated(samples, s => s.calendar)
        if (active && minutes) result.defaultMeeting = { minutes, calendar: calendar ?? 'local' }
        show('Meeting length', minutes ? `Your last two meetings were planned for ${minutes} minutes.` :
          'Geni uses the length you choose when scheduling a meeting.')
        break
      }
      case 'setup':
      case 'sources': {
        const same = events.get(row.series) ?? []
        const title = row.series === 'quick' ? 'Unplanned meetings' : same[0]?.title
        if (!title) break
        const replies = row.kind === 'setup' ? repeated(samples, s => s.replies) : undefined
        const screen = !phone && row.kind === 'setup' ? repeated(samples, s => s.screen) : undefined
        const ids = row.kind === 'sources' ? repeated(samples, s => s.sources?.slice().sort()) : undefined
        const sources = ids?.length && ids.every(hasSource) ? ids : undefined
        if (active && (sources || replies !== undefined || screen)) {
          const keys = row.series === 'quick' ? ['quick'] : same.filter(e => !e.cancelled && !e.past).map(e => e.id)
          for (const key of keys) {
            const hint = result.meetings[key] ??= {}
            if (replies !== undefined) hint.replies = replies
            if (screen) hint.screen = screen
            if (sources) hint.sources = sources
          }
        }
        show(geniShort(title, 70), row.kind === 'sources' ?
          (sources ? `You linked the same ${sources.length === 1 ? 'session' : sources.length + ' sessions'} twice. Review before linking again.` :
            'Geni checks which sessions you link to this meeting series.') :
          [replies !== undefined ? 'You last chose suggested replies ' + (replies ? 'on' : 'off') + ' twice.' : 'Your choices during meeting setup.',
            screen ? 'Your usual display will be marked.' : ''].join(' ').trim())
        break
      }
      case 'skill': {
        const skill = view.skills.find(s => s.id === row.skill && s.version === row.version)
        if (!skill) break
        if (active && count >= 2 && !result.favoriteSkills.includes(skill.id)) result.favoriteSkills.push(skill.id)
        const learned = samples[0].reads?.some(op => samples[1]?.reads?.includes(op))
        show('/' + skill.key, learned ? 'Geni prioritizes the same sources of evidence you used twice. It reads fresh information for each request.' : count > 1 ? 'Geni moves this shortcut up the slash menu.' : 'Recently used skill.')
        break
      }
      case 'focus': {
        const project = view.sessions.find(s => s.projectId === row.project)?.project
        if (!project) break
        if (active && count >= 3 && view.now - at < 14 * DAY && result.priorities.length < 3) result.priorities.push(row.project)
        const choices = samples.filter(s => !!s.worker && view.now - s.at < 14 * DAY)
        const preference = repeated(choices, s => [s.worker, s.scope])
        const preferred = preference && view.workers.find(w => w.id === preference[0] && w.scope === preference[1] &&
          w.projectId === row.project && w.confirmed && !w.accountChanged && w.auto && !w.mailbox)
        if (active && preferred) (result.preferredWorkers ??= []).push({ project: row.project, worker: preferred.id })
        show(geniShort(project, 70), preferred ? 'You chose ' + geniWorkerName(preferred) +
          ' twice for this project. Geni favors it when usage and workloads are equal.' :
          count >= 3 && view.now - at < 14 * DAY ? 'You handle decisions here. Geni puts this project first among equally urgent items.' :
            'Geni looks for the projects you return to.')
        break
      }
      case 'request': {
        if (count < 2) break
        if (view.skills.some(s => digest(normalize(s.instructions)) === row.fingerprint)) break
        const values = new Set<string>()
        const days = new Set<string>()
        let text: string | undefined, matched = 0
        for (const s of samples) {
          const request = requests.get(s.key)
          if (!request || privateText.test(request)) continue
          const slot = row.template ? requestSlot(request) : undefined
          const instructions = row.template ? slot?.template : request
          if (!instructions || digest(normalize(instructions)) !== row.fingerprint) continue
          if (slot) values.add(slot.value)
          text ??= instructions
          days.add(localFields(s.at, view.zone).day)
          ++matched
        }
        if (!text || matched < 2 || row.template && values.size < 2) break
        const name = geniShort(row.template ? text.replace(/ (?:for |about |on )?\{input\}$/i, '') : text, 44)
        const draft = matched >= 3 && days.size >= 2
        show(draft ? 'Make this a skill?' : 'Repeated request', row.template ? text.replace('{input}', '…') + ' · Choose a name each time.' : name,
          draft ? { kind: 'skill', instructions: text, name } : undefined)
        break
      }
      case 'call': {
        const worker = view.workers.find(w => w.id === row.worker && w.scope === row.scope && !w.accountChanged)
        if (!worker || !row.sources.every(hasSource)) break
        // The only copy of a custom instruction is the existing, user-reviewed
        // run title. A purged report cannot create a new schedule.
        const instructions = row.task === 'custom' ? data.runs.find(r => r.kind === 'custom' && r.completeTitle && r.account === account &&
          r.worker === worker.id && r.scope === row.scope && r.status === 'done' && !r.stale && digest(r.title) === row.instruction &&
          samples.some(s => s.key === digest(r.id)))?.title : undefined
        if (row.task === 'custom' && (!instructions || !report(instructions))) break
        const timing = weekdayRoutine(samples.filter(sample => sample.at > (row.reviewedAt || 0)), view)
        const call = reviewedCall(view, { kind: row.task, instructions, timing: 'weekdays', target: worker.id, when: timing?.when, sources: row.sources })
        const title = geniJobTitle(call)
        const jobs = view.schedules.filter(job => !job.finished && matches(job.call, row))
        const scheduled = jobs.length > 0
        const job = jobs[0]
        const possible = timing && view.connection.tools && !routeCall(view, call).reason
        // Never turn a one-off, automatic, paused or meeting-specific job
        // into another schedule. Only offer to move a single matching job.
        if (possible && jobs.length === 1 && !job.paused && job.editable !== false && !job.call.event &&
            job.call.timing === 'weekdays' && job.call.target === worker.id && job.call.scopes?.[worker.id] === row.scope &&
            Number.isFinite(job.due)) {
          const oldTime = localFields(job.due, view.zone).time
          const mins = (text: string) => Number(text.slice(0, 2)) * 60 + Number(text.slice(3))
          if (Math.abs(mins(oldTime) - mins(timing.time)) >= 45) {
            show(`Move ${title} to ${timing.time}?`,
              `Scheduled at ${oldTime}. You ran this near ${timing.time} on ${timing.count} weekdays with ${geniWorkerName(worker)}.`,
              { kind: 'call', call, edit: { id: job.id, version: job.version } })
            break
          }
        }
        const offer = possible && !scheduled
        show(offer ? `Schedule ${instructions ? '“' + title + '”' : title.toLowerCase()} at ${timing.time}?` : title,
          (timing ? `You ran it near ${timing.time} on ${timing.count} weekdays` : `You ran this ${count === 1 ? 'once' : count + ' times'}`) +
          ' with ' + geniWorkerName(worker) + '.' + (scheduled ? ' Already scheduled.' : ''),
          offer ? { kind: 'call', call } : undefined)
        break
      }
    }
  }
  for (const { mode, style } of hints.values()) if (style) ((result.style ??= {})[mode] ??= []).push(styles[style])
  result.habits.sort((a, b) => Number(!!b.action) - Number(!!a.action) || b.at - a.at)
  return result
}

export function forgetSkillPatterns(data: GeniData, id: string): void {
  for (const memory of Object.values(data.learning ?? {}))
    memory.rows = memory.rows.filter(row => !('skill' in row) || row.skill !== id)
}

export function changeMemory(data: GeniData, account: string, command: MemoryChange, now: number): string {
  const memory = book(data, account)
  switch (command.op) {
    case 'learn':
      memory.enabled = command.enabled
      memory.since = now
      return command.enabled ? 'Learning and preferences on.' : 'Learning and preferences paused.'
    case 'reset-memory':
      data.learning![account] = { ...blank(now), enabled: memory.enabled }
      return 'Forgot all habits and preferences for this account.'
    case 'mute-habit': {
      const row = memory.rows.find(item => item.id === command.id)
      requireThat(row, 'This pattern expired.')
      row.muted = command.muted
      return row.muted ? 'Geni will ignore that pattern.' : 'Geni can use this pattern again.'
    }
    case 'forget': {
      const note = memory.notes.find(item => item.id === command.id)
      if (note) {
        requireThat(note.version === command.version, 'That preference changed. Open it again.')
        memory.notes.splice(memory.notes.indexOf(note), 1)
      } else memory.rows = memory.rows.filter(item => item.id !== command.id)
      return 'Forgotten.'
    }
    case 'preference': {
      const previous = memory.notes.find(item => item.id === command.id)
      if (command.id) requireThat(previous && previous.version === command.version, 'That preference changed. Open it again.')
      else requireThat(memory.notes.length < 20, 'Forget a preference before adding another.')
      const text = command.text.trim()
      requireThat(!privateText.test(text), 'Keep private details and links out of preferences.')
      requireThat(!memory.notes.some(n => n.id !== command.id && normalize(n.text) === normalize(text) && n.area === command.area),
        'Geni already knows this.')
      memory.notes = [{ id: command.id ?? newId(), area: command.area, version: (previous?.version ?? 0) + 1, text },
        ...memory.notes.filter(item => item.id !== command.id)]
      return 'Preference saved.'
    }
  }
}
