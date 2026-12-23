import { isAgentCalendar } from './geni'
import { isTeamRole } from './geni-team'
import { stageLabels, validAssistantName, workLabels } from './geni-presence'
import { isAgentLogin } from './agent-account'
import { isPlace, validUI } from './geni-navigation'
import type { GeniResponse } from './geni'
import { isUsage } from './phone-report'

/** Validate the fields used by the phone before passing anything to React.
 * The owner still validates every subsequent write, including target versions. */
type Row = Record<string, unknown>
const row = (v: unknown): v is Row => !!v && typeof v === 'object' && !Array.isArray(v)
const str = (v: unknown) => typeof v === 'string'
const num = (v: unknown) => typeof v === 'number' && Number.isFinite(v)
const bool = (v: unknown) => typeof v === 'boolean'
const strings = (v: unknown) => Array.isArray(v) && v.every(str)
const fields = (r: Row, names: string) => names.split(' ').every(k => str(r[k]))
const opt = (r: Row, names: string) => names.split(' ').every(k => r[k] === undefined || str(r[k]))
const list = (v: unknown, check: (v: Row) => boolean) => Array.isArray(v) && v.every(item => row(item) && check(item))
const call = (v: unknown) => row(v) && fields(v, 'kind timing target') && strings(v.sources) &&
  (v.team === undefined || row(v.team) && str(v.team.id) && isTeamRole(v.team.role)) &&
  opt(v, 'instructions event folder') && (v.candidates === undefined || strings(v.candidates))
const draft = (v: unknown) => row(v) && fields(v, 'title calendar') && strings(v.guests) && num(v.minutes) &&
  (v.start === undefined || num(v.start))
function proposal(p: Row): boolean {
  switch (p.kind) {
    case 'open': return str(p.id)
    case 'native': return str(p.operation) && row(p.fields) && Object.values(p.fields).every(v => str(v) || num(v) || bool(v))
    case 'call': return call(p.call)
    case 'meeting': return draft(p.draft) && (p.id === undefined || str(p.id) && num(p.version))
    case 'session': return row(p.decision) && fields(p.decision, 'id version action') && opt(p.decision, 'text request quote goalId')
    case 'todo': return row(p.change) && str(p.change.action) && opt(p.change, 'text') &&
      (p.change.action === 'add' ? str(p.change.text) : row(p.change.ref) && str(p.change.ref.text) && num(p.change.ref.line))
  }
  return false
}
const work = (w: Row) => typeof w.kind === 'string' && Object.prototype.hasOwnProperty.call(workLabels, w.kind) &&
  (w.stage === undefined || typeof w.stage === 'string' && Object.prototype.hasOwnProperty.call(stageLabels, w.stage)) &&
  num(w.at) && opt(w, 'model connection scope') && (w.planning === undefined || bool(w.planning))
const chat = (m: Row) => fields(m, 'id text') && (m.role === 'assistant' || m.role === 'user') && num(m.at) &&
  (m.ui === undefined || validUI(m.ui)) && (m.place === undefined || isPlace(m.place)) &&
  (m.calendar === undefined || row(m.calendar) && str(m.calendar.label) &&
    (m.calendar.items === undefined || strings(m.calendar.items)) && (m.calendar.open === undefined || bool(m.calendar.open)) &&
    row(m.calendar.route) && ['agenda','meeting','new','edit','cancel','calendars','sources'].includes(String(m.calendar.route.mode)) &&
    opt(m.calendar.route,'event day filter') && (m.calendar.route.version === undefined || num(m.calendar.route.version)) &&
    (m.calendar.route.draft === undefined || draft(m.calendar.route.draft))) &&
  opt(m, 'goalId serviceRun inbox openWork') &&
  (m.quickReplies === undefined || Array.isArray(m.quickReplies) && m.quickReplies.length <= 8 &&
    m.quickReplies.every(value => typeof value === 'string' && value.length > 0 && value.length <= 100) &&
    new Set(m.quickReplies).size === m.quickReplies.length) &&
  (m.confirmSchedule === undefined || ['Schedule','Save changes','Remove'].includes(String(m.confirmSchedule))) &&
  (m.author === undefined || validAssistantName(m.author)) && (m.work === undefined || row(m.work) && work(m.work)) &&
  (m.progress === undefined || row(m.progress) && str(m.progress.query) && opt(m.progress, 'session') && num(m.progress.total) &&
    list(m.progress.rows, r => fields(r, 'version text'))) &&
  m.phase === undefined && m.checked === undefined && (m.meetingScope === undefined || str(m.meetingScope)) && (m.sources === undefined || strings(m.sources)) && (m.proposals === undefined || list(m.proposals, proposal))

function memory(m: unknown): boolean {
  return row(m) && bool(m.enabled) && strings(m.priorities) && strings(m.favoriteSkills) &&
    (m.quietSuggestions === undefined || bool(m.quietSuggestions)) &&
    (m.style === undefined || row(m.style) && Object.values(m.style).every(strings)) &&
    (m.preferredWorkers === undefined || list(m.preferredWorkers, entry => fields(entry, 'project worker'))) &&
    list(m.notes, n => fields(n, 'id area text') && num(n.version)) &&
    list(m.habits, h => fields(h, 'id title detail') && num(h.at) && num(h.count) &&
      (h.action === undefined || row(h.action) && (h.action.kind === 'call' && call(h.action.call) &&
        (h.action.edit === undefined || row(h.action.edit) && str(h.action.edit.id) && num(h.action.edit.version)) ||
        h.action.kind === 'skill' && fields(h.action, 'name instructions')))) &&
    (m.defaultMeeting === undefined || row(m.defaultMeeting) && num(m.defaultMeeting.minutes) && str(m.defaultMeeting.calendar)) &&
    row(m.meetings) && Object.values(m.meetings).every(r => row(r) && r.screen === undefined &&
      (r.replies === undefined || bool(r.replies)) && (r.sources === undefined || strings(r.sources)))
}
function snapshot(data: Row): boolean {
  if (data.notices !== undefined && (!row(data.notices) || typeof data.notices.count !== 'number' || data.notices.count < 0 ||
    !Number.isSafeInteger(data.notices.count) || !str(data.notices.version) || !/^[a-f0-9]{32}$/.test(data.notices.version))) return false
  if (!fields(data, 'epoch host zone') || !num(data.now) || !num(data.revision) || !bool(data.enabled) || !bool(data.paused) ||
      !num(data.reserve) || data.phones !== undefined || !opt(data, 'note historyVersion context')) return false
  if (data.draftScope !== undefined || data.setup !== undefined || data.profiles !== undefined || (data.memory !== undefined && !memory(data.memory)) ||
      (data.spaces !== undefined && (!list(data.spaces, s => fields(s, 'id name status') && num(s.count) &&
        (s.current === undefined || bool(s.current)))))) return false
  try { new Intl.DateTimeFormat('en', { timeZone: String(data.zone) }) } catch { return false }
  if (data.assistant !== undefined && !validAssistantName(data.assistant)) return false
  const workspace = data.work
  if (workspace !== undefined && (!row(workspace) ||
    !list(workspace.inbox, i => fields(i, 'id member run title next') && num(i.version) && num(i.at) && bool(i.handled) &&
      opt(i,'sender due') && (i.urgent === undefined || bool(i.urgent))) ||
    !list(workspace.links, l => fields(l, 'id workId kind') && ['inbox','session','meeting','run','followup'].includes(String(l.kind))) ||
    !list(workspace.suggestions, f => fields(f,'id event text')))) return false
  const goal = data.goal
  if (data.team !== undefined && !list(data.team, item => fields(item, 'id worker scope') && isTeamRole(item.role) &&
      bool(item.auto) && (item.billing === 'subscription' || item.billing === 'api') &&
      (item.connector === 'existing' || item.connector === 'managed'))) return false
  const checks = data.checks
  if (checks !== undefined && (!row(checks) || !num(checks.version) || !['hourly', 'daily', 'off'].includes(String(checks.frequency)) ||
      !Array.isArray(checks.queued) || !checks.queued.every(num) || !opt(checks, 'worker note') ||
      checks.next !== undefined && !num(checks.next) || checks.at !== undefined && !num(checks.at))) return false
  if (goal != null && (!row(goal) || !fields(goal, 'id title') || !strings(goal.sources) || !num(goal.missing))) return false
  const presence = data.presence
  if (presence !== undefined && (!row(presence) || !list(presence.active, work) ||
      typeof presence.suggestions !== 'string' || !['off', 'ready', 'limited', 'unavailable', 'quiet'].includes(presence.suggestions) ||
      (presence.lastCheck !== undefined && !num(presence.lastCheck)) ||
      (presence.latest !== undefined && (!row(presence.latest) || !work(presence.latest) || !num(presence.latest.ended) ||
        typeof presence.latest.outcome !== 'string' || !['completed', 'failed', 'stopped'].includes(presence.latest.outcome))))) return false
  const c = data.connection
  if (row(c) && c.expired !== undefined && c.expired !== true) return false
  if (row(c) && c.chatModel != null && !str(c.chatModel)) return false
  if (!row(c) || !str(c.name) || !opt(c, 'model') || !bool(c.available) || !bool(c.tools) || !row(c.tokens) || !num(c.tokens.input) ||
      !num(c.tokens.output) || !num(c.tokens.cached) || !num(c.tokens.requests) ||
      !isUsage({ readings: [], limits: c.windows })) return false
  if (c.routes !== undefined && (!row(c.routes) || !Object.values(c.routes).every(r => row(r) && str(r.name) && opt(r, 'model') &&
      bool(r.available) && isUsage({ readings: [], limits: r.windows })))) return false
  return list(data.sessions, s => fields(s, 'id version key host device runner agent project title state status line') &&
    bool(s.online) && num(s.at) && list(s.requests, q => fields(q, 'id kind text') && opt(q, 'folder danger') &&
      (q.choices === undefined || strings(q.choices)))) &&
    list(data.workers, w => fields(w, 'id host device runner name') && opt(w, 'account folder project scope root profile pool usageId meetingKey') && (w.login === undefined || isAgentLogin(w.login)) &&
      (w.teamOnly === undefined || bool(w.teamOnly)) &&
      num(w.busy) && isUsage({ readings: [], limits: w.windows, measured: w.usage })) &&
    list(data.schedules, j => str(j.id) && num(j.due) && num(j.version) && call(j.call) && (j.editable === undefined || bool(j.editable)) &&
      (j.last === undefined || row(j.last) && fields(j.last, 'status detail') && num(j.last.at))) &&
    list(data.runs, r => fields(r, 'id title agent host status') && num(r.at) && opt(r, 'session result teamId') && (r.discussion === undefined || row(r.discussion) && opt(r.discussion,'thread')) && strings(r.sources) &&
      (r.reviewedService === undefined || bool(r.reviewedService)) &&
      (r.findings === undefined || list(r.findings, f => fields(f, 'title next') && opt(f, 'sender source related due draft thread')))) &&
    list(data.insights, i => fields(i, 'id title detail kind') && strings(i.sources) &&
      (i.proposal === undefined || row(i.proposal) && proposal(i.proposal))) &&
    list(data.events, e => draft(e) && str(e.id) && num(e.version) && strings(e.sources) &&
      (e.reports === undefined || strings(e.reports)) && (e.approved === undefined || list(e.approved,t => fields(t,'id version'))) &&
      (e.brief === undefined || row(e.brief) && str(e.brief.text) && num(e.brief.at) && bool(e.brief.stale)) &&
      (e.recap === undefined || row(e.recap) && str(e.recap.text) && num(e.recap.at)) && e.call === undefined && e.endedAt === undefined && e.callSelection === undefined &&
      (e.hasChat === undefined || bool(e.hasChat))) &&
    (data.localHidden === undefined || bool(data.localHidden)) &&
    list(data.calendars, c => (isAgentCalendar(c.id) ?
      row(c.agent) && str(c.agent.worker) && bool(c.agent.checking) && bool(c.agent.automatic) &&
      bool(c.agent.canSchedule) && bool(c.agent.profileVerified) && (c.agent.through === undefined || num(c.agent.through)) :
      (c.id === 'google' || c.id === 'outlook') && c.agent === undefined) && opt(c, 'error account') &&
      (c.hidden === undefined || bool(c.hidden)) && (c.verified === undefined || bool(c.verified)) &&
      (c.access === undefined || row(c.access) && str(c.access.revision) && strings(c.access.profiles))) &&
    list(data.skills, s => fields(s, 'id key name instructions') && num(s.version)) &&
    list(data.activity, a => fields(a, 'id label detail') && num(a.at)) &&
    list(data.todos, t => str(t.text) && num(t.line) && bool(t.done) && opt(t, 'task workId'))
}

export function isGeniResponse(value: unknown): value is GeniResponse {
  if (!row(value)) return false
  const d = value.data
  switch (value.op) {
    case 'models': return list(d, model => fields(model, 'id label') && bool(model.tools))
    case 'snapshot': return row(d) && snapshot(d)
    case 'discussion': return list(d,m => fields(m,'id run text role') && num(m.at) && opt(m,'title sender thread') &&
      ['user','agent','draft','update','notice'].includes(String(m.role)))
    case 'history': return list(d, chat)
    case 'updates': return list(d, s => fields(s, 'id version text kind') && num(s.at))
    case 'ask': return row(d) && chat(d)
    case 'change': return row(d) && str(d.message) && opt(d, 'id session') && (d.failed === undefined || strings(d.failed))
  }
  return false
}
