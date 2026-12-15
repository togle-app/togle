import { assistantName } from '@shared/geni-presence'
import { useState } from 'react'
import { geniDate } from '@shared/geni'
import { activeHabits, preferenceArea, preferenceScope, type GeniHabit, type GeniPreference, type PreferenceArea } from '@shared/geni-memory'
import { useGeni } from './desktop'
import { Heading, Section, Toggle, ToolButton } from './Common'
import { Icon } from '../Icon'

function Habit({ item, compact = false }: { item: GeniHabit; compact?: boolean }) {
  const { client, state, view } = useGeni()
  const mute = () => void client.change({ op: 'mute-habit', id: item.id, muted: !item.muted })
  return <div className={compact ? 'g-confirm' : 'g-box'}>
    <div className="g-line">
      <b>{item.title}</b>
      {compact && <ToolButton title="Ignore this habit" icon="close" disabled={state.busy} onClick={mute} />}
    </div>
    <p>{item.detail}</p>
    {!compact && <small>{item.muted ? 'Ignored · ' : ''}{item.count} {item.count > 1 ? 'choices' : 'choice'} · {geniDate(item.at, view!.zone)}</small>}
    <div className="g-actions">
      {item.action && <button onClick={() => client.habit(item)}><Icon name={item.action.kind === 'call' ? 'calendar' : 'slash'} />
        {item.action.kind === 'call' ? item.action.edit ? 'Review new time' : 'Review schedule' : 'Review skill'}</button>}
      {compact ? <button className="link" onClick={() => client.push({ page: 'memory' })}>Why this?</button> : <>
        <button className="link" disabled={state.busy} onClick={mute}>{item.muted ? 'Use again' : 'Ignore'}</button>
        <button className="link" disabled={state.busy} onClick={() => void client.change({ op: 'forget', id: item.id })}>Forget</button>
      </>}
    </div>
  </div>
}

export function Routine({ calls = false }: { calls?: boolean }) {
  const { view } = useGeni()
  const first = activeHabits(view?.memory).find(h => !calls || h.action?.kind === 'call')
  return first ? <Habit compact item={first} /> : null
}

function Teach({ saved, initial }: { saved?: GeniPreference; initial?: string }) {
  const { client, state } = useGeni()
  const [original] = useState(saved)
  const [area, choose] = useState<PreferenceArea>(original?.area ?? preferenceScope(initial, state.mode))
  const [text, setText] = useState((original?.text ?? initial ?? '').slice(0, 240))
  const save = async () => {
    if (await client.change({ op: 'preference', area, text, id: original?.id, version: original?.version })) client.back()
  }
  return <>
    <Heading>{original ? 'Edit preference' : 'Teach ' + assistantName(state.view)}</Heading>
    <label>Use for<select value={area} onChange={e => choose(e.target.value as PreferenceArea)}>
      {(['all', 'agents', 'meeting'] as const).map(a => <option key={a} value={a}>{preferenceArea(a)}</option>)}
    </select></label>
    <label>What should {assistantName(state.view)} remember?<textarea rows={4} value={text} maxLength={240} autoFocus onChange={e => setText(e.target.value)}
      placeholder={area === 'meeting' ? 'Keep replies short and use my first language.' : 'Show blockers first. Group updates by project.'} /></label>
    <small>Relevant preferences go to your connected AI when you ask for help. They cannot grant permissions.</small>
    <button className="primary" disabled={!text.trim() || state.busy} onClick={() => void save()}>Save preference</button>
  </>
}

export function Memory({ initial, edit }: { initial?: string; edit?: string }) {
  const { client, state, view } = useGeni()
  const [confirm, setConfirm] = useState(false)
  const m = view!.memory
  if (!m) return <p>Update the host to use personal preferences.</p>
  const saved = m.notes.find(p => p.id === edit)
  if (edit && !saved) return <p>This preference is no longer available.</p>
  if (initial !== undefined || edit) return <Teach initial={initial} saved={saved} />
  return <>
    <Heading>What {assistantName(view)} remembers</Heading>
    <Toggle title="Learn my habits" checked={m.enabled} disabled={state.busy}
      detail="Learn from your choices on this desktop and linked phones. Pause to stop learning and applying preferences."
      onChange={enabled => void client.change({ op: 'learn', enabled })} />
    <p className="g-sub">Patterns stay on {view!.host} and expire after 90 days. {assistantName(view)} asks before creating a skill or schedule.</p>
    <Section title="Preferences" detail={<button className="link" onClick={() => client.push({ page: 'memory', initial: '' })}>Teach {assistantName(view)}</button>}>
      {!m.notes.length && <p className="g-sub">Try “Remember that I want a single sentence for each decision.”</p>}
      {m.notes.map(n => <div key={n.id} className="g-box">
        <small>{preferenceArea(n.area)}</small><p>{n.text}</p>
        <div className="g-actions">
          <button onClick={() => client.push({ page: 'memory', edit: n.id })}>Edit</button>
          <button className="link" disabled={state.busy} onClick={() => void client.change({ op: 'forget', id: n.id, version: n.version })}>Forget</button>
        </div>
      </div>)}
    </Section>
    <Section title="Habits">
      {!m.habits.length && <p className="g-sub">When you repeat a check, choose meeting settings or reuse a request, you’ll see what {assistantName(view)} learns here.</p>}
      {m.habits.map(item => <Habit key={item.id} item={item} />)}
    </Section>
    {confirm ? <div className="g-confirm">
      <b>Forget all preferences and patterns for this account?</b>
      <p>Your conversations, skills and schedules will stay as they are.</p>
      <div className="g-actions"><button onClick={() => setConfirm(false)}>Keep</button>
        <button className="g-danger" disabled={state.busy} onClick={() => {
          void client.change({ op: 'reset-memory' }).then(done => { if (done) setConfirm(false) })
        }}>Forget all</button></div>
    </div> : <button className="ghost" onClick={() => setConfirm(true)}>Reset memory</button>}
  </>
}
