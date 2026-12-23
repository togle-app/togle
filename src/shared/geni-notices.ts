import type { GeniInsight, GeniSession, GeniSnapshot } from './geni'

// The badge and the two chat clients must agree on what there is to review.
export const noticeInsights = (view: GeniSnapshot) =>
  view.insights.filter(i => i.kind !== 'meeting' && i.kind !== 'capacity' || i.priority < 6)

export const noticeHabits = (view: GeniSnapshot) =>
  view.memory?.enabled ? view.memory.habits.filter(h => !h.muted && h.action) : []

export type ChatNotice = {
  id: string
  title: string
  detail: string
  action: 'Open' | 'Review' | 'Answer'
} & (
  | { kind: 'session'; session: GeniSession }
  | { kind: 'insight'; item: GeniInsight }
  | { kind: 'memory' | 'spaces' }
)

/** Live links, never saved as chat history. Reading one does not resolve it. */
export function chatNotices(view: GeniSnapshot): ChatNotice[] {
  const rows: ChatNotice[] = []
  for (const item of noticeInsights(view)) {
    const session = item.sources.length === 1 && view.sessions.find(s => s.id === item.sources[0])
    if (session && (item.kind === 'waiting' || item.kind === 'failure' || item.kind === 'question')) {
      const request = session.requests[0]
      const verb = request?.kind === 'question' ? 'needs an answer' : request ? 'needs approval' :
        item.kind === 'failure' ? 'reported a problem' : session.state === 'waiting' ? 'is waiting' : 'requested a review'
      rows.push({
        id: item.id, kind: 'session', session, title: session.agent + ' ' + verb,
        detail: [session.title, session.host].filter(Boolean).join(' · '),
        action: request?.kind === 'question' ? 'Answer' : request ? 'Review' : 'Open'
      })
    } else {
      rows.push({ id: item.id, kind: 'insight', item, title: item.title, detail: item.detail, action: 'Review' })
    }
  }
  const habits = noticeHabits(view)
  if (habits.length) rows.push({ id: 'habits', kind: 'memory', title: 'Suggested routines', detail: habits[0].title, action: 'Review' })
  for (const space of view.spaces ?? []) {
    if (!space.current && space.status === 'online' && space.count > 0) rows.push({
      id: 'space/' + space.id, kind: 'spaces', title: space.name, detail: space.count + ' to review in this workspace', action: 'Open'
    })
  }
  return rows
}
