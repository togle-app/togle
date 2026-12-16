import { homeInsights } from './geni-goal'
import { agentScope } from './geni-client'
import { recentAgentWork } from './geni-logic'
import { todoFocus } from './geni-todos'
import type { GeniSnapshot } from './geni'

/** A single live action comes before the conversation. Detailed lists live in Togle. */
export function nextCard(view: GeniSnapshot) {
  const focus = todoFocus(view)
  const insights = homeInsights(view)
  const priority = insights[0]
  const recent = recentAgentWork(view.sessions)[0]
  const todo = view.checks && focus.next && (!priority || priority.priority > 2 || focus.next.rank === 0)
  const kind = view.goal ? 'goal' : todo ? 'todo' : priority ? 'insight' : recent ? 'recent' : 'empty'
  const { working, waiting } = agentScope(view)
  const status = [working && working + ' working', waiting && waiting + ' waiting', focus.count && focus.count + ' open to-do' +
    (focus.count > 1 ? 's' : '')].filter(Boolean).join(' · ')
  const changed = view.catchUp && view.sessions.filter(s => s.at > view.catchUp!.from && s.at <= view.catchUp!.to)
  return { priority, recent, status, kind, focus, changed, more: insights.length - Number(kind === 'insight') }
}
