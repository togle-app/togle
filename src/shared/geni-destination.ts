import type { GeniPage } from './geni-client'

/** These destinations live in the app, independently of whether chat is visible. */
export function destination(action: GeniPage) {
  switch (action.page) {
    case 'home': return
    case 'calls': case 'checks': case 'report': return 'todo'
    case 'delegate': return action.call.timing === 'now' ? 'agents' : 'todo'
    case 'meeting-list': case 'event': case 'sources': case 'call-sources': case 'recordings': case 'calendars': return 'meetings'
    case 'models': case 'settings': case 'profiles': case 'spaces': case 'space':
    case 'workers': case 'worker': case 'skills': case 'skill': case 'memory': return 'settings'
    case 'review':
      if (action.proposal.kind === 'todo') return 'todo'
      if (action.proposal.kind === 'native' && /^(?:meeting|call|capture)\./.test(action.proposal.operation)) return 'meetings'
      return 'agents'
    default: return 'agents'
  }
}
