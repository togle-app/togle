import { useState } from 'react'
import { eligibleForGoal, goalProgress, suggestedSessions } from '@shared/geni-goal'
import { assistantName } from '@shared/geni-presence'
import { Heading, SessionPicker } from './Common'
import { useGeni } from './desktop'
import { Icon } from '../Icon'

export function Goal() {
  const { state, view, client, openTask } = useGeni()
  const goal = view?.goal
  if (!view || !goal) return null
  const edit = () => client.push({ page: 'goal' })
  const progress = goalProgress(view)!
  const { first, attention, sessions, summary, missing, group } = progress
  return <section className="g-goal">
    <div className="g-line"><small>Current goal</small>
      {!!sessions.length && <button className="link" onClick={() => client.push({ page: 'pick', action: 'review', ids: goal.sources })}>{group}</button>}
      <button className="link" onClick={edit}>Edit goal</button></div>
    <b>{goal.title}</b>
    <p>{summary}</p>
    {!!missing && <small>{missing} unavailable · Check the device or sign-in</small>}
    <div className="g-actions">
      {first && <button className="link" onClick={() => attention ? client.insight(attention) : openTask(first.id)}>
        {attention ? 'Review blocker' : 'Open session'}<Icon name="chevron" size={12} /></button>}
      {!!sessions.length && <button className="link" disabled={!!state.pending || state.busy}
        onClick={() => void client.planGoal(goal.id)}>Plan next steps</button>}
    </div>
  </section>
}

export function GoalEditor({ initial }: { initial?: string }) {
  const { view, client, state } = useGeni()
  const v = view!
  const [base] = useState(v.goal)
  const [title, setTitle] = useState(initial ?? base?.title ?? '')
  const [selection, select] = useState<string[] | undefined>(initial ? undefined : base?.sources)
  const sessions = v.sessions.filter(eligibleForGoal)
  const ids = selection ?? suggestedSessions(title, sessions)
  const changed = v.goal?.id !== base?.id
  const disabled = state.busy || changed || !!state.pending
  const valid = title.trim() && title.length <= 240 && ids.length && ids.every(id => sessions.some(s => s.id === id))
  const save = (plan: boolean) => void client.saveGoal(base?.id, title.trim(), ids, plan)
  return <>
    <Heading>{base ? 'Edit goal' : 'Set goal'}</Heading>
    <label>What should the agents accomplish?
      <input value={title} maxLength={240} autoFocus placeholder="Ship the pricing page by Friday" onChange={e => setTitle(e.target.value)} />
    </label>
    <p className="g-sub">{assistantName(v)} follows these sessions, flags blockers and drafts next steps. You review each message before it goes out.</p>
    {changed && <p className="g-note">This goal changed elsewhere. Reopen it to see the latest version.</p>}
    {!!base?.missing && <p className="g-note">Saving removes {base.missing} unavailable session{base.missing === 1 ? '' : 's'}.</p>}
    {selection === undefined && !!ids.length && <small>Suggested from the goal. Adjust the selection below.</small>}
    <SessionPicker view={v} value={ids} onChange={select} sessions={sessions} />
    {base && <button className="link" disabled={disabled} onClick={() => void client.saveGoal(base.id, undefined, [])}>Clear goal</button>}
    <div className="g-goal-save g-sticky">
      <small>{v.proactive ? 'AI suggestions include this goal.' : 'Following uses local checks.'} Planning uses {v.connection.model || v.connection.name}.</small>
      <div className="g-line">
        <button disabled={disabled || !valid} onClick={() => save(false)}>Save goal</button>
        <button className="primary" disabled={disabled || !valid} onClick={() => save(true)}>Save &amp; plan</button>
      </div>
    </div>
  </>
}
