import { useState } from 'react'
import { assistantName, ASSISTANT_PURPOSE, jobRoutes, routeLabel, validAssistantName } from '@shared/geni-presence'
import { GENI_SKILLS, safeSkillKey } from '@shared/geni-logic'
import type { GeniSkill } from '@shared/geni'
import { Icon } from '../Icon'
import { Heading, Row, Section, Toggle } from './Common'
import { useGeni } from './desktop'

function AssistantName({ current }: { current: string }) {
  const { client, state } = useGeni()
  const [name, setName] = useState(current)
  const trimmed = name.trim()
  const valid = validAssistantName(trimmed)
  return <form className="g-assistant-form" onSubmit={e => {
    e.preventDefault()
    if (!state.busy && valid && trimmed !== current) void client.change({ op: 'assistant-name', name: trimmed })
  }}>
    <label htmlFor="g-name">Assistant name</label>
    <div className="g-line">
      <input id="g-name" autoComplete="off" value={name} maxLength={24} onChange={e => setName(e.target.value)} />
      {trimmed !== current && <button className="primary" disabled={state.busy || !valid}>Save name</button>}
    </div>
    <p className="g-sub">{valid ? ASSISTANT_PURPOSE : 'Start with a letter. Use up to 24 characters.'}</p>
  </form>
}

export function Preferences() {
  const { view, state, client, settings } = useGeni()
  const v = view!
  const [allow, setAllow] = useState('')
  const [clear, setClear] = useState(false)
  if (v.setup?.locked || v.setup?.unreadable) return <>
    <Heading>Geni settings</Heading>
    {!v.setup.unreadable && <Row icon="sparkle" title="Open AI settings" note="Reconnect the AI account used by this workspace." onClick={() => settings('connections')} />}
    {(!v.setup.unreadable || (v.spaces?.length ?? 0) > 1) && <Row icon="server" title="Geni workspaces"
      note="Switch to another workspace" onClick={() => client.push({ page: 'spaces' })} />}
  </>
  const phones = v.phones ?? []
  const active = v.enabled && !v.paused
  const event = state.mode === 'meeting' ? state.event : undefined
  return <>
    <Heading>Geni settings</Heading>
    <AssistantName current={assistantName(v)} key={assistantName(v)} />
    <div className="g-box">
      <Row icon="sparkle" title={routeLabel(v.connection) || 'Set up AI'} note={v.host + ' · ' + (v.connection.available ?
        v.connection.tools ? 'Connected' : 'Chat only' : 'Check your connection')} onClick={() => settings('ai')} />
      <details className="g-detail"><summary>Models by task</summary>
        {jobRoutes(v.connection).map(([label, route]) => <p key={label}>{label} · {routeLabel(route)}{!route.available && ' · Offline'}</p>)}
      </details>
      <Toggle title="Geni on this desktop" detail="Turning this off also disconnects Geni on linked phones."
        checked={v.enabled} onChange={enabled => void client.change({ op: 'enable', enabled })} disabled={state.busy} />
      {v.enabled && <Toggle title="AI suggestions" checked={v.proactive} disabled={state.busy}
        detail={'Use ' + routeLabel(v.connection.routes?.background ?? v.connection) + ' to suggest priorities from changes in work and usage. This uses tokens. Local alerts stay on.'}
        onChange={enabled => void client.change({ op: 'proactive', enabled })} />}
    </div>
    {v.profiles && <Row icon="agents" title="Agent accounts" note="Detected sign-ins · Add another account"
      onClick={() => client.push({ page: 'profiles' })} />}
    {v.setup && !v.profiles && <Row icon="server" title="Geni workspaces" note="Separate work and personal accounts"
      onClick={() => client.push({ page: 'spaces' })} />}
    <Section title="Personalize">
      {v.memory && <Row icon="sparkle" title={'What ' + assistantName(v) + ' remembers'} note={v.memory.enabled ? 'Preferences and learned habits' : 'Learning paused'} onClick={() => client.push({ page: 'memory' })} />}
      {v.team && <Row icon="agents" title="My team" note="Connect profiles and set up service agents" onClick={() => client.push({ page: 'team' })} />}
      <Row icon="slash" title="Skills" note="Create shortcuts for repeat requests" onClick={() => client.push({ page: 'skills' })} />
      <Row icon="usage" title="Usage & reserve" note={'Keep ' + v.reserve + '% available'} onClick={() => client.push({ page: 'usage' })} />
      {!v.profiles && <Row icon="agents" title="Worker access" note="Projects, accounts and work inbox" disabled={!active} onClick={() => client.push({ page: 'workers' })} />}
      <Row icon="calendar" title="Calendars" onClick={() => client.push({ page: 'calendars' })} />
    </Section>
    <Section title="Phone access" detail={<button className="link" onClick={() => settings('devices')}>Devices</button>}>
      {!phones.length && <Row icon="phone" title="Add a device" note="Pair a phone to use this Geni on the go." onClick={() => settings('devices')} />}
      {phones.map(p => <div className="g-box" key={p.id}>
        <Toggle title={p.name} checked={p.allowed} disabled={state.busy || !p.allowed && (!p.eligible || !v.enabled)}
          detail={!p.eligible ? 'Allow actions and chat replies in Devices.' : p.allowed ? 'Full Geni access' : 'Paired phone'}
          onChange={on => {
            if (on) setAllow(p.id)
            else void client.change({ op: 'allow-phone', id: p.id, allowed: false })
          }} />
        {allow === p.id && !p.allowed && p.eligible && <div className="g-confirm">
          <b>Trust {p.name} to manage this workspace?</b>
          <p>This phone can read Geni history and work reports, use your AI plan, direct agents across devices, change YOLO,
            schedule tasks and meetings, invite guests and edit to-dos. Live audio, screens and replies stay on this desktop.</p>
          <div className="g-actions"><button onClick={() => setAllow('')}>Cancel</button>
            <button className="primary" disabled={state.busy || !v.enabled} onClick={() => {
              setAllow('')
              void client.change({ op: 'allow-phone', id: p.id, allowed: true })
            }}>Allow access</button></div>
        </div>}
      </div>)}
    </Section>
    {!!state.messages.length && !(state.mode === 'meeting' && (state.live || state.after)) && <Section title="Conversation">
      {!clear ? <button onClick={() => setClear(true)}>Clear this chat</button> :
        <div className="g-confirm"><p>Clear this conversation on {v.host} and connected phones? Your agents and sessions stay as they are.</p>
          <div className="g-actions"><button onClick={() => setClear(false)}>Cancel</button>
            <button className="g-danger" disabled={state.busy} onClick={() => {
              setClear(false)
              void client.change({ op: 'clear', event, mode: state.mode })
            }}>Clear chat</button></div></div>}
    </Section>}
  </>
}

export function Skills() {
  const { view, client } = useGeni()
  return <>
    <Heading action={<button className="primary" onClick={() => client.push({ page: 'skill' })}><Icon name="plus" />New skill</button>}>Skills</Heading>
    <p className="g-sub">Type / in Ask Geni to see skills for the current conversation.</p>
    {view?.team && <Section title="Team setup">{teamShortcuts.map(([key, name]) =>
      <Row key={key} icon="agents" title={name} note={'/' + key} onClick={() => client.push({ page: 'team', role: teamPage(key) })} />
    )}</Section>}
    {!view!.skills.length && <p className="g-note">Save a request you use often, like “Summarize what’s blocking the release and who needs an answer.”</p>}
    {view!.skills.map(s => <Row key={s.id} title={s.name} note={'/' + s.key} icon="slash"
      onClick={() => client.push({ page: 'skill', id: s.id })} />)}
  </>
}

export function SkillForm({ skill, initial, draft }: { skill?: GeniSkill; initial?: string; draft?: string }) {
  const { state, view, client } = useGeni()
  const [original] = useState(skill)
  const [name, setName] = useState((skill?.name ?? initial ?? '').slice(0, 60))
  const [key, setKey] = useState(skill?.key)
  const [instructions, setInstructions] = useState(skill?.instructions ?? draft ?? '')
  const [removing, setRemoving] = useState(false)
  const slug = safeSkillKey(key ?? name)
  const conflict = GENI_SKILLS.some(item => item[0] === slug) || view!.skills.some(s => s.key === slug && s.id !== original?.id)
  const save = async (remove = false) => {
    const result = await client.change(remove && original ? { op: 'delete-skill', id: original.id, version: original.version } :
      { op: 'save-skill', id: original?.id, version: original?.version, name, key: slug, instructions })
    if (result) client.back()
  }
  return <>
    <Heading>{original ? 'Edit skill' : 'Create a skill'}</Heading>
    <label>Name<input value={name} placeholder="Morning review" maxLength={60} onChange={e => setName(e.target.value)} /></label>
    <label>Shortcut<div className="g-input"><span>/</span><input value={key ?? slug} maxLength={32} placeholder="morning-review"
      onChange={e => setKey(e.target.value.replace(/^\//, ''))} onBlur={() => setKey(slug)} /></div></label>
    {conflict && <small>That shortcut is already in use.</small>}
    <label>Instructions<textarea value={instructions} onChange={e => setInstructions(e.target.value)} rows={6} maxLength={4000}
      placeholder="Review recent agent activity for {input}. Give me the three most important decisions." /></label>
    <small>Use {'{input}'} for details you’ll add after /{slug || 'shortcut'}. Saved skills are shared with phones allowed on this desktop.</small>
    <div className="g-actions">
      <button className="primary" disabled={state.busy || !name.trim() || !instructions.trim() || !slug || conflict}
        onClick={() => void save()}>Save skill</button>
      {original && (removing ? <><button onClick={() => setRemoving(false)}>Keep</button>
        <button disabled={state.busy} className="g-danger" onClick={() => void save(true)}>Confirm delete</button></> :
        <button onClick={() => setRemoving(true)}>Delete</button>)}
    </div>
  </>
}
import { teamPage, teamShortcuts } from '@shared/geni-team'
