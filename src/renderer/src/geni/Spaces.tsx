import { useState } from 'react'
import type { SpaceMember } from '@shared/geni-space'
import { Heading, Row, Section, Toggle } from './Common'
import { useGeni } from './desktop'

export function Spaces() {
  const { state, view, client } = useGeni()
  const spaces = view?.spaces ?? []
  const setup = view?.setup
  const selected = spaces.find(s => s.current)
  const [archive, confirm] = useState(false)
  if (!setup) return null
  const locked = !!state.live || state.busy
  return <>
    <Heading>Geni workspaces</Heading>
    <p className="g-sub">Separate work and personal accounts on {view!.host}. Each workspace has its own AI connection, agents, memory, calendars, jobs and phone access.</p>
    {state.live && <p className="g-note">Finish this meeting before switching on the desktop.</p>}
    {spaces.length > 0 && <div className="g-box">
      {spaces.map(s => <Row key={s.id} icon={s.current ? 'sparkle' : 'agents'} title={s.name}
        note={[s.current && 'Selected', s.status, s.count > 0 && s.count + ' to review'].filter(Boolean).join(' · ')}
        disabled={locked || s.current} onClick={() => void client.change({ op: 'space-switch', id: s.id })} />)}
    </div>}
    {!setup.unreadable && <>
      <div className="g-actions">
        <button className="primary" disabled={locked} onClick={() => client.push({ page: 'space' })}>New workspace</button>
        {selected && !setup.locked && <button disabled={locked} onClick={() => client.push({ page: 'space', id: selected.id })}>Edit agents</button>}
      </div>
      <Section title="On this computer">
        <Row icon="monitor" disabled={!!setup.locked} title="Agent accounts" note="See sign-ins across devices" onClick={() => client.push({ page: 'profiles' })} />
        {selected && <Row icon="wrench" title="Worker access" note="Set projects, limits and inbox access"
          disabled={!!setup.locked || !view?.enabled} onClick={() => client.push({ page: 'workers' })} />}
      </Section>
      {!!setup.archived?.length && <Section title="Archived">
        <p className="g-sub">Restoring opens the workspace with its saved agents. Schedules stay paused. Phone access and AI suggestions stay off until you enable them.</p>
        {setup.archived.map(saved => <Row key={saved.id} title={'Restore ' + saved.name}
          note={saved.reason} disabled={locked || !!saved.reason}
          onClick={() => void client.change({ op: 'space-restore', id: saved.id, revision: setup.revision })} />)}
      </Section>}
      {selected && (archive ? <div className="g-confirm">
        <b>Archive {selected.name}?</b>
        <p>Geni will stop monitoring these agents. You can restore this workspace later with schedules paused and phone access off.
          {spaces.length === 1 && ' Your original Geni will return with the same safeguards.'}</p>
        <div className="g-actions"><button onClick={() => confirm(false)}>Keep</button>
          <button className="g-danger" disabled={locked} onClick={() => void client.change({ op: 'space-archive', id: selected.id, revision: setup.revision })}>Archive workspace</button></div>
      </div> : <button className="link" disabled={locked} onClick={() => confirm(true)}>Archive {selected.name}</button>)}
    </>}
  </>
}

export function SpaceForm({ id }: { id?: string }) {
  const { view, state, client, settings } = useGeni()
  const setup = view!.setup!
  const [initial] = useState(setup)
  const [name, setName] = useState(view!.spaces?.find(s => s.id === id)?.name ?? '')
  const [source, setSource] = useState(initial.source)
  const [members, setMembers] = useState<SpaceMember[]>(() => !id ? [] :
    initial.choices.filter(m => m.selected).map(m => ({ id: m.id, login: m.login, existing: m.existing })))
  const connection = setup.sources.find(s => s.id === source)
  const unavailable = members.some(m => !setup.choices.some(w => w.id === m.id && w.login === m.login && !w.mismatch))
  const save = () => void client.change({ op: 'space-save', revision: initial.revision, id, source, name, members })
  return <>
    <Heading>{id ? 'Edit workspace' : 'New workspace'}</Heading>
    <label>Workspace name<input placeholder="Work" value={name} maxLength={40} onChange={e => setName(e.target.value)} autoFocus /></label>
    <label>Geni’s AI connection<select value={source} onChange={e => setSource(e.target.value)} disabled={!!id}>
      {!connection && <option value={source}>Choose a connection</option>}
      {setup.sources.map(s => <option key={s.id} disabled={!s.available} value={s.id}>{s.name}{!s.available && ' · Offline'}</option>)}
    </select></label>
    {connection?.available && <small>Chat, replies, screenshots and background work use this connection.</small>}
    {(!id || !connection?.available) && <button className="link" onClick={() => settings('connections')}>Manage AI connections</button>}
    <Section title="Agents in this workspace" detail={<button className="link" onClick={() => void client.refresh(true)}>Refresh</button>}>
      {!setup.choices.length && <p className="g-sub">No agents found. You can add them later.</p>}
      {setup.choices.map(w => {
        const member = members.find(m => m.id === w.id)
        const assigned = w.assigned || (!id && w.selected ? view!.spaces?.find(s => s.current)?.name : undefined)
        const mismatch = w.mismatch || member && member.login !== w.login
        return <div key={w.id} className="g-box">
          <Toggle title={w.name} detail={[w.host, assigned ? 'In ' + assigned : mismatch ? 'Sign-in changed' :
            w.status === 'verified' ? 'Verified sign-in' : w.login ? 'Sign-in detected' : w.status === 'signed-out' ? 'Signed out' : 'Unverified account'].join(' · ')}
            checked={!!member} disabled={!!assigned || !member && (!!mismatch || w.status === 'signed-out')} onChange={on => setMembers(on ?
              [...members, { id: w.id, login: w.login }] : members.filter(item => item.id !== w.id))} />
          {member && !mismatch && w.login && <Toggle title="Include older sessions"
            detail="Also show sessions without a recorded sign-in from this profile." checked={!!member.existing}
            onChange={existing => setMembers(members.map(m => m === member ? { ...m, existing } : m))} />}
          {member && w.status === 'signed-out' && <small>Sign in with the agent first, then refresh the list.</small>}
          {member && w.status !== 'signed-out' && !w.login && <small>This agent cannot confirm a sign-in. Its sessions are grouped by this installation. Automatic delegation stays off.</small>}
        </div>
      })}
    </Section>
    {!id && !setup.separated && <p className="g-note">Your original Geni will be set aside. You can return to it by archiving all workspaces. Jobs will stay paused and phone access off until you turn them back on.</p>}
    {unavailable && <p className="g-note">Remove the agent with a changed sign-in before saving.</p>}
    <div className="g-sticky">
      <button className="primary" disabled={state.busy || !!state.live || !name.trim() || !connection?.available || unavailable}
        onClick={save}>{id ? 'Save workspace' : 'Create workspace'}</button>
    </div>
  </>
}
