import { isAgentCalendar, GENI_RESERVES, geniDate, geniJobTitle, type GeniCommand, type GeniProposal, type GeniSnapshot } from './geni'
import type { GeniPage } from './geni-client'
import { operationTitle } from './geni-operations'

export type GeniNative = Extract<GeniProposal, { kind: 'native' }>
export type CommonReview = { title: string; detail?: string; danger?: boolean; route:
  { kind: 'change'; value: GeniCommand } | { kind: 'page'; value: GeniPage } | { kind: 'meeting'; id?: string } |
  { kind: 'agents' | 'todo' | 'missing' }
}

/** Only an explicit button press can apply a proposal. Each condition here
 * is also checked at the owner on the desktop before applying a write. */
export function commonReview(view: GeniSnapshot, p: GeniNative): CommonReview | undefined {
  const { operation: op, fields: f } = p
  const title = operationTitle(op)
  const id = String(f.id)
  const missing: CommonReview = { title, detail: 'This item changed or is no longer available.', route: { kind: 'missing' } }
  const change = (value: GeniCommand, detail: string, danger = false): CommonReview =>
    ({ title, detail, danger, route: { kind: 'change', value } })
  const page = (value: GeniPage, detail?: string): CommonReview => ({ title, detail, route: { kind: 'page', value } })
  switch (op) {
    case 'agents.open': return { title, route: { kind: 'agents' } }
    case 'todo.open': return { title, route: { kind: 'todo' } }
    case 'geni.settings':
    case 'geni.phones': return page({ page: 'settings' })
    case 'geni.reserve': return GENI_RESERVES.some(x => x === f.percent) ?
      change({ op: 'reserve', percent: Number(f.percent) }, 'Keep ' + f.percent + '% available for other work.') : page({ page: 'usage' })
    case 'geni.workers': return page({ page: 'workers' })
    case 'schedule.edit': {
      const job = view.schedules.find(j => j.id === id && j.version === f.revision && !j.finished)
      if (!job || typeof f.when !== 'number') return missing
      const call = { ...job.call, when: f.when }
      if (typeof f.weekdays === 'boolean') call.timing = f.weekdays ? 'weekdays' : 'once'
      return page({ page: 'delegate', call, edit: { id, version: job.version } },
        geniJobTitle(call) + ' · ' + geniDate(f.when, view.zone))
    }
    case 'memory.open': return page({ page: 'memory' })
    case 'memory.setEnabled': return change({ op: 'learn', enabled: !!f.enabled }, f.enabled ? 'Use learned habits and preferences.' : 'Pause personal learning.')
    case 'memory.clear': return page({ page: 'memory' }, 'Use Reset memory to review and confirm.')
    case 'preference.add': return page({ page: 'memory', initial: String(f.text ?? '') })
    case 'preference.edit':
    case 'preference.forget': {
      const pref = view.memory?.notes.find(n => n.id === id && n.version === f.revision)
      if (!pref) return missing
      return op === 'preference.edit' ? page({ page: 'memory', edit: id }, pref.text) :
        change({ op: 'forget', id, version: pref.version }, pref.text, true)
    }
    case 'habit.review':
    case 'habit.forget':
    case 'habit.ignore': {
      const item = view.memory?.habits.find(h => h.id === id && !h.muted)
      if (!item) return missing
      if (op === 'habit.forget') return change({ op: 'forget', id }, item.title, true)
      if (op === 'habit.ignore') return change({ op: 'mute-habit', id, muted: true }, item.title)
      const a = item.action
      if (a?.kind === 'call') return page({ page: 'delegate', call: a.call }, item.detail)
      if (a?.kind === 'skill') return page({ page: 'skill', name: a.name, instructions: a.instructions }, item.detail)
      return page({ page: 'memory' }, item.detail)
    }
    case 'profiles.open': return view.profiles ? page({ page: 'profiles' }) : missing
    case 'workspaces.open': return view.setup || view.spaces?.length ? page({ page: 'spaces' }) : missing
    case 'schedule.remove':
    case 'schedule.setEnabled': {
      const job = view.schedules.find(j => j.id === id && j.version === f.revision)
      if (!job) return missing
      const action = op === 'schedule.remove' ? 'remove' : f.enabled ? 'resume' : 'pause'
      return { ...change({ op: 'schedule', id, version: job.version, action },
        geniJobTitle(job.call) + ' · ' + geniDate(job.due, view.zone), action === 'remove'),
        title: action === 'remove' ? 'Remove schedule' : f.enabled ? 'Resume schedule' : 'Pause schedule' }
    }
    case 'agentCall.seen': {
      const report = view.runs.find(r => r.id === id)
      return report ? change({ op: 'seen', id }, report.title + ' · ' + report.agent + ' · ' + report.host) : missing
    }
    case 'skill.create': return page({ page: 'skill', name: String(f.title || ''), instructions: String(f.text || '') })
    case 'skill.edit':
    case 'skill.delete': {
      const skill = view.skills.find(s => s.id === id && s.version === f.revision)
      if (!skill) return missing
      return op === 'skill.edit' ? page({ page: 'skill', id }, skill.name) :
        change({ op: 'delete-skill', id, version: skill.version }, skill.name + ' · /' + skill.key, true)
    }
    case 'calendar.connect':
    case 'calendar.disconnect': return page({ page: 'calendars' }, 'Choose a calendar and confirm on this desktop.')
    case 'calendar.sync': {
      if (isAgentCalendar(f.provider)) {
        const current = view.calendars.find(c => c.id === f.provider && c.agent)
        return current ? change({op:'sync',calendar:current.id},
          (current.account || 'Agent calendar') + ' · Read only. Uses this profile’s allowance.') : missing
      }
      return f.provider === 'google' || f.provider === 'outlook' ?
        change({ op: 'sync', calendar: f.provider }, f.provider === 'google' ? 'Google Calendar' : 'Outlook Calendar') : missing
    }
    case 'events.open': return { title, route: { kind: 'meeting' } }
    case 'event.edit':
    case 'event.cancel':
    case 'prep.open':
    case 'prep.selectSources': {
      const event = view.events.find(e => e.id === id && e.version === f.revision)
      if (!event) return missing
      const { title: name, minutes, start, calendar, guests, version } = event
      const label = name + (start ? ' · ' + geniDate(start, view.zone) : '')
      if (op === 'prep.open') return { title, detail: label, route: { kind: 'meeting', id } }
      if (op === 'prep.selectSources') return page({ page: 'sources', id }, label)
      if (event.readOnly) return { ...missing, detail: 'Change this event in its original calendar.' }
      if (op === 'event.edit') return page({ page: 'event', id, draft: { title: name, minutes, start, calendar, guests } }, label)
      return { ...change({ op: 'cancel-event', id, version, notifyGuests: guests.length ? true : undefined },
        label + (guests.length ? '\nYour calendar will notify ' + guests.join(', ') + '.' : ''), true),
        title: guests.length ? 'Cancel meeting & notify guests' : 'Cancel meeting' }
    }
  }
}

export function proposalLabel(p: GeniProposal) {
  switch (p.kind) {
    case 'session': {
      const d = p.decision
      return d.action === 'yolo' ? 'Review YOLO change' : d.action === 'stop' ? 'Review stop' :
        d.action === 'send' ? 'Review message' : 'Review answer'
    }
    case 'open': return 'Open session'
    case 'call': return p.call.timing === 'now' ? 'Review agent call' : 'Review schedule'
    case 'meeting': return p.id ? 'Review meeting changes' : p.draft.start ? 'Review meeting' : 'Prepare meeting'
    case 'todo': return 'Review to-do'
    case 'native': return operationTitle(p.operation)
  }
}
