import { GENI_SOURCE_LIMIT, geniShort, type GeniSession, type GeniSnapshot } from './geni'
import { orderSessions } from './geni-logic'

export const eligibleForGoal = (s: GeniSession) =>
  s.online && !s.accountChanged && !s.inbox && !s.terminal && (s.read || s.send)

export const canDraftForGoal = (s: GeniSession) =>
  eligibleForGoal(s) && s.send && s.state === 'idle' && !s.requests.length && !s.queue

/** Suggest matches while the owner edits. Titles never confer access or establish identity. */
export function suggestedSessions(title: string, sessions: GeniSession[]): string[] {
  const words = (s: string) => s.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []
  const keys = new Set(words(title).filter(w => w.length >= 3 && !/^(the|for|and|with|from|this|that|our|new|all|get|make|check|finish|ready|ship|agent|agents|work)$/.test(w)))
  if (!keys.size) return []
  return sessions.filter(eligibleForGoal).map(session => {
    const terms = new Set(words(session.title + ' ' + session.project))
    const score = [...keys].filter(k => terms.has(k)).length
    return { session, score }
  }).filter(row => row.score).sort((a, b) => b.score - a.score || orderSessions(a.session, b.session))
    .slice(0, GENI_SOURCE_LIMIT).map(row => row.session.id)
}

export function goalProgress(view: GeniSnapshot) {
  const goal = view.goal
  if (!goal) return
  const sessions = view.sessions.filter(s => goal.sources.includes(s.id) && eligibleForGoal(s)).sort(orderSessions)
  const decision = sessions.find(s => s.requests.length || s.state === 'waiting')
  const failed = sessions.find(s => s.state === 'failed')
  const active = sessions.filter(s => s.state === 'working')
  const blocked = view.insights.find(i => i.kind === 'blocked' && sessions.some(s => i.sources.includes(s.id)))
  const first = decision ?? failed ?? sessions.find(s => blocked?.sources.includes(s.id))
  const attention = first && view.insights.find(i => i.sources.includes(first.id) &&
    ['waiting', 'failure', 'question', 'blocked'].includes(i.kind))
  const missing = goal.missing + goal.sources.length - sessions.length
  const group = sessions.length + (sessions.length === 1 ? ' session' : ' sessions')
  const summary = first ? first.agent + ' on ' + first.host + (decision ? ' needs a decision' : failed ? ' failed' : ' is blocked') +
    ' · ' + geniShort(attention?.detail || first.requests[0]?.text || first.title, 125) :
    !sessions.length ? 'Choose available sessions to continue.' :
    active.length ? active.length + ' of ' + sessions.length + ' working · no pending decisions' :
    'No agents working. Check the results before finishing.'
  return { sessions, first, attention, summary, missing, group }
}

/** Surface the goal's relevant items first within each severity. */
export function homeInsights(view: GeniSnapshot) {
  const goal = view.goal
  if (!goal) return view.insights
  const focus = (ids: string[]) => Number(ids.some(id => goal.sources.includes(id)))
  return [...view.insights].sort((a,b) => a.priority - b.priority || focus(b.sources) - focus(a.sources))
}
