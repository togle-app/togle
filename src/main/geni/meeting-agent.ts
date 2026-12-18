import { setTimeout as delay } from 'node:timers/promises'
import { meetingSources, type MeetingSource } from '@shared/meeting-sources'
import type { GeniEvent, GeniSession, GeniSnapshot, GeniTarget, WorkerPolicy } from '@shared/geni'
import type { Check, GeniWorkspace } from './workspace'
import { requireThat } from './validation'

function sessionFor(view: GeniSnapshot, source: MeetingSource): GeniSession | undefined {
  if (source.kind === 'coding') return view.sessions.find(s => s.id === source.id && !s.inbox)
  const row = view.runs.find(r => r.id === source.version && r.teamId && !r.discussion && r.reviewedService && !r.stale)
  const worker = row && view.workers.find(w => w.id === row.worker)
  return worker && view.sessions.find(s => s.id === row?.session && s.inbox && s.device === worker.device && s.runner === worker.runner)
}

/** Deliberately accepts neither transcript nor conversation. Once sent, this
 * is a normal user-visible turn in the chosen agent's own chat. */
export async function askMeetingAgent(options: {
  workspace: GeniWorkspace; policies: WorkerPolicy[]; snapshot(): Promise<GeniSnapshot>; view: GeniSnapshot
  event?: GeniEvent; target: GeniTarget; text: string; check: Check; signal: AbortSignal
}) {
  const { workspace, policies, snapshot, view, event, target, text, check, signal } = options
  const original = meetingSources(view,event).find(s => s.id === target.id && s.version === target.version)
  requireThat(original?.canAsk, 'Choose an available agent that is ready for a question.')
  const initial = sessionFor(view,original)
  requireThat(initial?.send && initial.state === 'idle' && !initial.queue && !initial.requests.length, 'The agent is busy. Try again when it finishes.')
  const session = { ...initial }
  check()
  const status = await workspace.decide({action:'send',id:session.id,version:session.version,text},policies,check,view.assistant)
  check()
  requireThat(!/^Queued/i.test(status), 'The agent queued the question. Check its conversation for the answer.')
  const resolve = async () => {
    check()
    const now = await snapshot()
    check()
    const source = meetingSources(now,event).find(s => s.id === original.id && s.profile === original.profile)
    const current = source && sessionFor(now,source)
    requireThat(source && current?.id === session.id && current.origin === session.origin && current.online &&
      current.runner === session.runner && current.device === session.device && current.read && !current.accountChanged,
    'The agent or its profile changed. No answer was added to the meeting.')
    return {source,current}
  }
  for (let attempt = 0; attempt < 75; attempt++) {
    if (attempt) await delay(attempt < 6 ? 500 : 1200, undefined, { signal })
    const {source,current} = await resolve()
    requireThat(!['stopped','failed','waiting'].includes(current.state),
      'The agent needs attention. Open its conversation to continue.')
    if (current.state !== 'idle' || current.version === session.version) continue
    const answer = await workspace.meetingReply(current,text,view.assistant)
    if (!answer) continue
    requireThat((await resolve()).current.version === current.version, 'The conversation changed. Check the answer in the agent’s chat.')
    return {source,answer}
  }
  throw new Error('The agent is still working. Open its conversation to see the reply.')
}
