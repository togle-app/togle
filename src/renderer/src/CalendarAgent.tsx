import { useState } from 'react'
import { AgentMark } from './AgentMark'
import { Icon } from './Icon'
import './calendar-agent.css'

type Profile = { id: string; name: string; host: string; runner: string; scope?: string; folder?: string }
export function CalendarProfile({ profiles, busy, connect, additional }: {
  additional?: boolean
  profiles: Profile[]
  busy: boolean
  connect: (profile: Profile) => void
}) {
  const [selection, choose] = useState('')
  const key = (w: Profile) => w.id + '/' + w.scope
  const worker = profiles.find(w => key(w) === selection) || (!selection && profiles.length === 1 ? profiles[0] : undefined)
  const picker = <section className="cal-agent-picker">
    <label>Use an agent’s calendar
      <small>Read the next 7 days through a profile with calendar MCP access. Each check uses that profile’s allowance.</small>
      {!!profiles.length && <select value={worker ? key(worker) : ''} aria-label="Calendar agent profile"
        disabled={busy} onChange={e => choose(e.target.value)}>
        <option value="">Choose a profile…</option>
        {profiles.map(w => <option key={key(w)} value={key(w)}>{w.name} · {w.host}</option>)}
      </select>}
    </label>
    {worker && !worker.folder && <small>Togle will create a private working folder for this profile.</small>}
    {!profiles.length ? <small>Sign in to another profile in Settings → Agents to add a calendar.</small> :
      <button className="primary small" disabled={busy || !worker} onClick={() => worker && connect(worker)}>
        <Icon name="calendar" size={14}/>Check calendar</button>}
  </section>
  return additional ? <details className="cal-more-profiles"><summary>Add another profile</summary>{picker}</details> : picker
}

export function AgentFeed({ profile, label, synced, error, busy, checking, automatic, canSchedule, change, visible, toggle }: {
  visible?: boolean
  toggle?: () => void
  profile?: { name: string; runner: string }
  label: string
  synced?: string
  error?: string
  busy: boolean
  checking: boolean
  automatic: boolean
  canSchedule: boolean
  change: (action: 'sync' | 'disconnect' | 'manual' | 'automatic') => void
}) {
  const [confirm, setConfirm] = useState(false)
  return <section className="cal-agent-feed">
    <label>
      {toggle && <input type="checkbox" disabled={busy} checked={visible} aria-label={'Show '+label+' on agenda'} onChange={toggle}/>}
      {profile ? <AgentMark name={label} runner={profile.runner}/> : <strong>{label}</strong>}
    </label>
    <small role="status">{checking ? 'Checking calendar…' : synced ? 'Read only · Checked ' + synced : 'Waiting for a successful check'}</small>
    {error && <p role="alert">{error}</p>}
    {synced && !automatic && !canSchedule && !error && !checking &&
      <small>Repeat checks need a current subscription allowance.</small>}
    {confirm ? <>
      <small>Stop checking this calendar and remove its events from the agenda? Your private prep stays in Togle.</small>
      <div className="g-actions">
        <button className="small" disabled={busy} onClick={() => change('disconnect')}>Confirm disconnect</button>
        <button className="link small" onClick={() => setConfirm(false)}>Keep</button>
      </div>
    </> : <>
      {(canSchedule || automatic) && <label>
        <input type="checkbox" checked={automatic} disabled={busy} onChange={() => change(automatic ? 'manual' : 'automatic')}/>
        Check every 30 minutes
      </label>}
      <div className="g-actions">
        <button className="small" disabled={busy || checking} onClick={() => change('sync')}><Icon name="refresh" size={14}/>Check now</button>
        <button className="link small" disabled={busy} onClick={() => setConfirm(true)}>Disconnect</button>
      </div>
    </>}
  </section>
}
