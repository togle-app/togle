import { isPlace } from '@shared/geni-navigation'
import { isTeamRole } from '@shared/geni-team'
import { validAssistantName } from '@shared/geni-presence'
import { SPACE_MEMBERS } from '@shared/geni-space'
import { remoteFolderName, remoteFolderPath } from '@shared/reach'
import { isDeviceId } from '@shared/courier-protocol'
import {
  isAgentCalendar, GENI_RESERVES, GENI_SOURCE_LIMIT, GENI_TEXT_LIMIT, type GeniCall, type GeniCommand, type GeniDecision,
  type GeniEventDraft, type GeniOwnerCommand, type GeniQuery, type GeniTodo
} from '@shared/geni'
import { inboxIntent, safeSkillKey, GENI_SKILLS } from '@shared/geni-logic'
import { hideSecrets } from '@shared/secret-redaction'

export function requireThat(ok: unknown, message = 'Check the request and try again.'): asserts ok {
  if (!ok) throw new Error(message)
}
const object = (value: unknown) => !!value && typeof value === 'object' && !Array.isArray(value)
const word = (value: unknown, limit = 500) => typeof value === 'string' && !!value.trim() &&
  !/[\0-\x08\x0b-\x1f\x7f]/.test(value) && value.length <= limit
const prose = (value: unknown, limit = GENI_TEXT_LIMIT) => typeof value === 'string' && !!value.trim() &&
  value.length <= limit && !/[\0-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(value)
const bool = (value: unknown) => typeof value === 'boolean'
const optional = (value: unknown, check: (item: unknown) => boolean) => value === undefined || check(value)
const version = (v: unknown) => typeof v === 'number' && Number.isSafeInteger(v) && v > 0
const timestamp = (at: number) => version(at) && at <= 8_640_000_000_000_000
const ids = (v: unknown, max = GENI_SOURCE_LIMIT): v is string[] => Array.isArray(v) && v.length <= max &&
  new Set(v).size === v.length && v.every(id => word(id))
const reviewedSources = (v: unknown) => Array.isArray(v) && v.length <= 36 &&
  v.every(item => object(item) && word(item.id) && word(item.version)) && ids(v.map(row => row.id), 36)
const calendar = (value: unknown) => value === 'google' || value === 'outlook'
const id = (value: unknown) => typeof value === 'string' && /^[a-f0-9]{24,32}$/.test(value)

function checkDecision(d: GeniDecision): void {
  requireThat(object(d) && word(d.id) && id(d.version))
  switch (d.action) {
    case 'send': return requireThat(prose(d.text) && optional(d.quote, item => prose(item, 1200)) && optional(d.goalId, id))
    case 'stop': return requireThat(!d.keep || word(d.keep.id) && d.keep.id !== d.id && id(d.keep.version))
    case 'yolo': return requireThat(bool(d.enabled))
    case 'decide': return requireThat(word(d.request) && bool(d.allow))
    case 'reply': return requireThat(word(d.request) && prose(d.text))
    case 'choose': return requireThat(word(d.request) && Number.isSafeInteger(d.choice) && d.choice >= 0 && d.choice < 10)
    default: throw new Error('That session control is unavailable.')
  }
}

function checkTodo(c: GeniTodo): void {
  requireThat(object(c))
  if (c.action !== 'add') requireThat(c.ref && Number.isSafeInteger(c.ref.line) && c.ref.line >= 0 && word(c.ref.text, 8000))
  switch (c.action) {
    case 'add':
    case 'edit': return requireThat(word(c.text, 1000), 'Write a to-do on one line.')
    case 'remove': return
    case 'link': return requireThat(c.task === null || word(c.task))
    case 'done': return requireThat(bool(c.done))
    default: throw new Error('That to-do control is unavailable.')
  }
}

export function checkCall(call: GeniCall): void {
  if (call?.team !== undefined) requireThat(object(call.team) && id(call.team.id) && isTeamRole(call.team.role) &&
    call.kind === 'inbox' && call.target !== 'auto' && !call.event && !call.instructions && (call.timing === 'now' || call.timing === 'weekdays'))
  requireThat(object(call) && ['release', 'inbox', 'custom'].includes(call.kind) && word(call.target) &&
    ['now', 'once', 'weekdays', 'daily'].includes(call.timing) && ids(call.sources) && optional(call.event, id) &&
    optional(call.folder, value => word(value, 4096)), 'Choose a task and an agent.')
  if (call.timing !== 'now') requireThat(call.when && timestamp(call.when) && call.when < Date.UTC(2200, 0, 1),
    'Choose a date and time.')
  if (call.kind === 'custom') {
    requireThat(prose(call.instructions) && !call.instructions?.trim().startsWith('/'), 'Write instructions for the agent.')
    requireThat(!inboxIntent(call.instructions!), 'Use Company inbox to keep this request with a designated work agent.')
  } else requireThat(!call.instructions, 'Use Custom task for your own instructions.')
  if (call.kind === 'release') requireThat(call.sources.length > 0, 'Choose at least one session to check.')
  else requireThat(!call.sources.length, 'Only a release check shares session titles and statuses.')
  if (call.sources.length) requireThat(object(call.sourceVersions) && call.sources.every(key =>
    Object.hasOwn(call.sourceVersions!, key) && id(call.sourceVersions![key])), 'Review the selected sessions again.')
  const auto = call.target === 'auto'
  if (auto) requireThat(call.kind === 'release' && ids(call.candidates, 60) && call.candidates.length > 0,
    'Choose the workers Geni may use.')
  else requireThat(call.candidates === undefined || ids(call.candidates, 0))
  const chosen = auto ? call.candidates! : [call.target]
  requireThat(object(call.scopes) && Object.keys(call.scopes!).length === chosen.length &&
    chosen.every(key => Object.hasOwn(call.scopes!, key) && id(call.scopes![key])), 'Review the selected agent and folder again.')
}

export function checkEvent(d: GeniEventDraft): void {
  requireThat(object(d) && word(d.title, 160), 'Add a meeting title.')
  requireThat(d.calendar === 'local' || calendar(d.calendar))
  requireThat(d.start === undefined || timestamp(d.start) && d.start < Date.UTC(2200, 0, 1), 'Choose a valid date and time.')
  requireThat(Number.isSafeInteger(d.minutes) && d.minutes >= 5 && d.minutes <= 24 * 60, 'Choose a duration between 5 minutes and 24 hours.')
  requireThat(Array.isArray(d.guests) && d.guests.length <= 50 &&
    d.guests.every(value => word(value, 254) && /^[^\s@<>,]+@[^\s@<>,]+\.[^\s@<>,]+$/.test(value)) &&
    new Set(d.guests.map(value => value.toLowerCase())).size === d.guests.length, 'Check the guest email addresses.')
  requireThat(d.calendar === 'local' ? !d.guests.length : !!d.start,
    'Use a connected calendar and a date to invite guests.')
}

function checkChange(c: GeniCommand | GeniOwnerCommand, owner: boolean): void {
  requireThat(object(c))
  switch (c.op) {
    case 'inbox-handle': return requireThat(id(c.id) && version(c.version) && bool(c.handled))
    case 'inbox-ask':
      return requireThat(id(c.member) && (c.thread === undefined ? c.version === undefined : id(c.thread) && version(c.version)) &&
        prose(c.text, 2000) && hideSecrets(c.text) === c.text && (c.draft === true || c.draft === undefined),
        'Choose the conversation again and leave out passwords, keys and private codes.')
    case 'link-work':
    case 'unlink-work':
      requireThat(object(c.source) && ['session','meeting','inbox','run','followup'].includes(c.source.kind) &&
        (c.source.kind === 'session' ? word(c.source.id) : id(c.source.id)))
      if (c.op === 'unlink-work') return requireThat(id(c.workId))
      return requireThat(word(c.version, 80) && (c.todo === undefined || object(c.todo) &&
        Number.isSafeInteger(c.todo.line) && c.todo.line >= 0 && word(c.todo.text, 500)))
    case 'run-job': return requireThat(id(c.id) && version(c.version))
    case 'dismiss-followup':
    case 'team-run': return requireThat(id(c.id))
    case 'todo-checks': {
      requireThat(Number.isSafeInteger(c.version) && c.version >= 0 && ['hourly', 'daily', 'off'].includes(c.frequency))
      const batch = c.batch
      if (!batch) return
      requireThat(object(batch) && word(batch.worker) && id(batch.scope) && Array.isArray(batch.items) &&
        batch.items.length > 0 && batch.items.length <= (c.frequency === 'off' ? 1 : 12) &&
        batch.items.every(t => object(t) && Number.isSafeInteger(t.line) && t.line >= 0 && word(t.text, 1000) &&
          !t.text.trim().startsWith('/') && !inboxIntent(t.text) && hideSecrets(t.text) === t.text) &&
        new Set(batch.items.map(t => t.line)).size === batch.items.length, 'Select current to-dos without credentials, commands or mailbox requests.')
      return
    }
    case 'model':
      return requireThat((c.model === null || word(c.model, 240)) && (c.previous === null || word(c.previous, 240)), 'Choose a model from this connection.')
    case 'goal':
      return requireThat(optional(c.previous, id) && Array.isArray(c.sources) && c.sources.length <= GENI_SOURCE_LIMIT &&
        c.sources.every(s => object(s) && word(s.version)) && ids(c.sources.map(s => s.id)) && (c.title === undefined
        ? !!c.previous && !c.sources.length
        : word(c.title, 240) && !/[\r\n]/.test(c.title) && hideSecrets(c.title) === c.title && c.sources.length > 0),
      'Use a short goal without credentials and choose the sessions to follow.')
    case 'assistant-name':
      return requireThat(validAssistantName(c.name) && hideSecrets(c.name) === c.name, 'Use a name beginning with a letter, up to 24 characters.')
    case 'space-switch': return requireThat(id(c.id))
    case 'learn': return requireThat(bool(c.enabled))
    case 'reset-memory': return
    case 'forget': return requireThat(id(c.id) && optional(c.version, version))
    case 'mute-habit': return requireThat(id(c.id) && bool(c.muted))
    case 'preference':
      requireThat((c.id === undefined && c.version === undefined || id(c.id) && version(c.version)) &&
        word(c.text, 240) && hideSecrets(c.text) === c.text && ['all','meeting','agents'].includes(c.area),
      'Use a short preference with no credentials.')
      return
    case 'reschedule':
      requireThat(!c.call?.team, 'Schedule team reviews in chat.')
      requireThat(id(c.id) && version(c.version))
      checkCall(c.call)
      return requireThat(c.call.timing !== 'now', 'Choose a future time.')
    case 'pause': return requireThat(bool(c.paused))
    case 'catch-up': return
    case 'reserve': return requireThat(GENI_RESERVES.some(p => p === c.percent))
    case 'dismiss': return requireThat(word(c.id, 3000))
    case 'read-notices': return requireThat(id(c.version))
    case 'seen':
    case 'cancel': return requireThat(id(c.id))
    case 'session': return checkDecision(c.decision)
    case 'answers': {
      requireThat(Array.isArray(c.decisions) && c.decisions.length > 0 && c.decisions.length <= GENI_SOURCE_LIMIT)
      c.decisions.forEach(checkDecision)
      requireThat(ids(c.decisions.map(d => d.id)) && c.decisions.every(d => d.action === 'reply' && d.text ===
        (c.decisions[0] as GeniDecision & { text: string }).text), 'Choose the questions that share this answer.')
      return
    }
    case 'todo': return checkTodo(c.change)
    case 'call':
      requireThat(!c.call?.team, 'Start a team review in chat.')
      return checkCall(c.call)
    case 'schedule': return requireThat(id(c.id) && version(c.version) && ['pause', 'resume', 'remove'].includes(c.action))
    case 'save-skill':
      requireThat(c.id === undefined || id(c.id) && version(c.version))
      requireThat(word(c.name, 60) && word(c.key, 32) && safeSkillKey(c.key) === c.key &&
        !GENI_SKILLS.some(([key]) => key === c.key) && prose(c.instructions), 'Choose a unique shortcut, name and instructions.')
      requireThat(hideSecrets(c.instructions) === c.instructions, 'Leave credentials out of reusable instructions.')
      return
    case 'delete-skill':
    case 'cancel-event': return requireThat(id(c.id) && version(c.version))
    case 'save-event':
      requireThat(c.id === undefined || id(c.id) && version(c.version))
      return checkEvent(c.draft)
    case 'calendar-visibility': return requireThat((calendar(c.calendar) || isAgentCalendar(c.calendar) || c.calendar === 'local') && bool(c.hidden))
    case 'sources': return requireThat(id(c.id) && version(c.version) && ids(c.ids) &&
      (c.reports === undefined || ids(c.reports, 24) && c.reports.every(r => /^report\/[a-f0-9]{24,32}$/.test(r))) &&
      optional(c.reviewed, reviewedSources))
    case 'clear': return requireThat(optional(c.event, id))
    case 'sync': return requireThat(calendar(c.calendar) || isAgentCalendar(c.calendar))
  }
  requireThat(owner, 'Change these settings at the selected desktop.')
  switch (c.op) {
    case 'team-save':
      return requireThat(isTeamRole(c.role) && word(c.worker) && id(c.scope) && optional(c.previous, id) &&
        (c.billing === 'subscription' || c.billing === 'api') && bool(c.auto) &&
        (c.connector === 'existing' || c.connector === 'managed' && c.auto) &&
        optional(c.folder, v => word(v, 4096)), 'Review the team role, profile and connection.')
    case 'team-remove': return requireThat(id(c.id))
    case 'team-schedule': return requireThat(id(c.id) && timestamp(c.when) &&
      (c.edit === undefined || object(c.edit) && id(c.edit.id) && version(c.edit.version)))
    case 'space-save': {
      requireThat(optional(c.id, id) && id(c.revision) && word(c.name, 40) && word(c.source, 140) &&
        Array.isArray(c.members) && c.members.length <= SPACE_MEMBERS &&
        c.members.every(m => object(m) && word(m.id) && optional(m.login, id) && optional(m.existing, bool)) &&
        new Set(c.members.map(m => m.id)).size === c.members.length, 'Check this workspace and its agents.')
      return
    }
    case 'space-archive': case 'space-restore': return requireThat(id(c.id) && id(c.revision))
    case 'enable-live':
    case 'disable-live': return requireThat(word(c.call))
    case 'meeting-setup': return requireThat(word(c.call) && bool(c.replies) && optional(c.screen, v => word(v, 100)))
    case 'profile-add':
      return requireThat((c.agent === 'claude' || c.agent === 'codex') && word(c.name, 50) &&
        optional(c.directory, value => word(value, 4096)), 'Name this profile and choose its agent.')
    case 'profile-remove':
    case 'profile-signin': return requireThat(word(c.id, 40))
    case 'assignment': return requireThat(c.action === 'focus' || c.action === 'close')
    case 'create-folder': return requireThat(isDeviceId(c.device) && word(c.workspace) && remoteFolderPath(c.parent) && remoteFolderName(c.name),
      'Choose a folder under the shared project.')
    case 'enable':
    case 'proactive': return requireThat(bool(c.enabled))
    case 'allow-phone': return requireThat(word(c.id) && bool(c.allowed))
    case 'worker': {
      const w = c.worker
      return requireThat(object(w) && word(w.id) && (w.folder === '' || word(w.folder, 4096)) && bool(w.auto) && bool(w.mailbox) &&
        optional(w.login, id) && optional(w.pool, value => value === 'geni' || id(value)) &&
        optional(w.account, value => word(value, 60)) && optional(w.project, value => word(value, 80)),
      'Check the folder, project, and account label.')
    }
    case 'meeting-recap': return requireThat(id(c.id) && version(c.version) && word(c.call) &&
      prose(c.text, 6000) && hideSecrets(c.text) === c.text && Array.isArray(c.followUps) && c.followUps.length <= 20 &&
      c.followUps.every(text => word(text,300) && !/[\r\n]/.test(text) && hideSecrets(text) === text),
      'Review the recap and follow-ups. Leave out passwords and private codes.')
    case 'calendar-agent':
      return requireThat(c.action === 'connect' ? word(c.worker) && id(c.scope) :
        ['disconnect', 'manual', 'automatic'].includes(c.action) && isAgentCalendar(c.calendar))
    case 'calendar-access': return requireThat((calendar(c.calendar) || isAgentCalendar(c.calendar)) && id(c.revision) &&
      ids(c.profiles, 64) && c.profiles.every(id))
    case 'calendar':
      return requireThat(calendar(c.calendar) && ['connect', 'disconnect', 'cancel'].includes(c.action) &&
        optional(c.clientId, item => word(item, 500)) && optional(c.clientSecret, item => word(item, 500)))
    default: throw new Error('That operation is unavailable.')
  }
}

/** The authenticated phone channel still carries untrusted data, as does IPC. */
export function checkQuery(value: unknown, owner: boolean): asserts value is GeniQuery {
  requireThat(object(value) && JSON.stringify(value).length <= 48_000)
  const query = value as GeniQuery
  switch (query.op) {
    case 'models': return requireThat(id(query.epoch))
    case 'snapshot': return requireThat(optional(query.refresh, bool))
    case 'discussion': return requireThat(id(query.context) && id(query.member) && optional(query.thread,id))
    case 'history': return requireThat(optional(query.event, id) && optional(query.context, id) &&
      (query.call === undefined || owner && word(query.call) && id(query.context) && query.mode === 'meeting'))
    case 'updates': return requireThat(optional(query.context, id) && (query.ids === undefined || ids(query.ids, 40)))
    case 'ask': {
      const p = query.prompt
      requireThat(id(query.epoch) && object(p) && id(p.id) && (p.mode === 'agents' || p.mode === 'meeting') && prose(p.text) &&
        (p.screen === undefined || p.screen === 'chat' || isPlace(p.screen)) && optional(p.skill, id) && optional(p.event, id) && optional(p.session, word) &&
        (p.intent === undefined || ['reply', 'recap', 'impact', 'draft', 'updates', 'goal'].includes(p.intent)))
      if (p.choiceOf !== undefined) requireThat(id(p.choiceOf) && p.mode === 'agents' && p.text.length <= 100 &&
        !p.skill && !p.session && !p.intent && !p.context && !p.answerTo && !p.additional && !p.selected)
      if (p.answerTo !== undefined) requireThat(id(p.answerTo) && p.mode === 'agents' && !p.skill && !p.session &&
        !p.intent && /^(Confirm|Cancel)$/.test(p.text))
      if (p.intent === 'goal') requireThat(p.mode === 'agents' && id(p.goalId) && !p.skill && !p.session)
      else requireThat(p.goalId === undefined)
      if (p.intent === 'updates') requireThat(!p.image && !p.turn && !p.skill)
      if (p.mode === 'agents') requireThat(!p.event && !p.live && !p.after && !p.turn && !p.image)
      if (p.checkAgent !== undefined) requireThat(owner && p.live && !p.after && !p.turn && !p.image &&
        !p.intent && !p.session && !p.skill && !p.acceptedChecks && !p.selected && !p.additional && !p.context &&
        object(p.checkAgent) && word(p.checkAgent.id) && word(p.checkAgent.version) &&
        prose(p.text, 2000) && hideSecrets(p.text) === p.text && !/^\s*\//.test(p.text), 'Choose a live agent and type only your question.')
      if (p.acceptedChecks !== undefined) requireThat(owner && (p.live || p.after) && p.selected && ids(p.acceptedChecks, 36) && p.acceptedChecks.every(id))
      if (p.selected !== undefined) requireThat(owner && (p.live || p.after) && !p.additional && reviewedSources(p.selected))
      if (p.brief !== undefined) requireThat(p.brief === true && p.event && !p.live && !p.after && !p.skill)
      if (p.additional !== undefined) requireThat(owner && (p.live || p.after) && ids(p.additional, GENI_SOURCE_LIMIT))
      if (p.context !== undefined) requireThat(owner && (p.live || p.after) && !p.turn && Array.isArray(p.context) &&
        p.context.length <= 8 && p.context.every(row => object(row) && ['user', 'assistant'].includes(row.role) && prose(row.text, 800)))
      if (p.after !== undefined)
        requireThat(owner && word(p.after) && !p.live && !p.turn && !p.image && p.intent !== 'reply',
          'Saved meeting help is available on the desktop that took notes.')
      else if (p.live || p.turn || p.image || p.intent === 'reply' || p.intent === 'impact' || p.intent === 'recap')
        requireThat(owner && word(p.live) && optional(p.image, id) && optional(p.turn, word),
          'Live meeting help is available on the desktop running the call.')
      return
    }
    case 'change':
      requireThat(object(query.request) && id(query.request.id) && id(query.request.epoch))
      return checkChange(query.request.change, owner)
    default: throw new Error('Update Togle to use this feature.')
  }
}
