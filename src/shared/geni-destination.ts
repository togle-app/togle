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
    case 'review': return action.proposal.kind === 'todo' ? 'todo' : 'agents'
    default: return 'agents'
  }
}
