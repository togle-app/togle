import { useState } from 'react'
import { plural } from './data'
import { Agent, Icon, Mark } from './icons'
import { Account, Btn, Meter, Segmented, Switch } from './parts'
import { Access, ask } from './geni'
import { Code } from './pair'
import { addDevice, addable, carryOn, isReady, offerSetup, openView, put, removeDevice, reset, sessionsOn, setSchedule, toast, useStore } from './store'

const ORDER = ['waiting', 'review', 'working', 'idle', 'done']
export const sorted = list => [...list].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state))

export function SessionList({ device, onOpen }) {
  const s = useStore()
  const list = sorted(sessionsOn(s, device))
  if (!list.length) return <p className="none">No agents on this device.</p>
  return (
    <ul className="session-list">
      {list.map(x => <li key={x.id}><button type="button" onClick={() => onOpen(x.id)}><Mark kind={x.state} /><span><b>{x.title}</b><small>{x.moving ? `Moving to ${s.devices[x.moving].name}` : x.line}</small></span><small className="session-where">{x.project}</small><Agent id={x.agent} /></button></li>)}
    </ul>
  )
}
export function Plans({ device }) {
  if (!device.plans.length) return <p className="none">No agent is signed in here yet.</p>
  return <ul className="plans">{device.plans.map((p, i) => <li key={i}><Agent id={p.agent} /><span><b>{p.name}</b><small>{p.account}, {p.resets}</small></span><Meter value={p.left} label={`${p.name} ${p.account}: ${p.left}% left`} /><em>{p.left}% left</em></li>)}</ul>
}
export function Schedules({ device }) {
  if (!device.schedules.length) return <p className="none">Nothing scheduled.</p>
  return <ul className="schedules">{device.schedules.map(j => <li key={j.id} data-off={!j.on || undefined}><Icon name={j.geni ? 'spark' : 'clock'} size={15} /><span><b>{j.title}</b><small>{j.when}. {j.on ? j.next + '.' : 'Off.'}</small></span><Switch on={j.on} label={j.title} onChange={on => setSchedule(device.id, j.id, on)} /></li>)}</ul>
}
/** The one thing that goes wrong with work on a laptop: it stops when the lid closes. */
export function SleepNote({ where = 'desktop' }) {
  const s = useStore()
  const here = sessionsOn(s, 'laptop').filter(x => x.state !== 'done' && !x.moving)
  if (!here.length || !s.devices.server) return null
  return (
    <div className="sleep-note"><Icon name="moon" size={16} /><p>{plural(here.length, 'agent')} {here.length === 1 ? 'pauses' : 'pause'} when this laptop sleeps.</p>
      <Btn onClick={() => carryOn(here.map(x => x.id), 'server')}>Continue {here.length === 1 ? 'it' : 'them'} on build-server</Btn>
      <Btn kind="quiet" onClick={() => ask('What stops when my laptop sleeps?', where)}>Choose</Btn></div>
  )
}

export function DevicesView() {
  const s = useStore()
  const left = addable(s)
  return (
    <div className="page devices">
      <header className="page-head"><h1>Devices</h1><p className="lead">Sessions, schedules and plan limits stay with the device that runs them. Your inbox and calendar are the same on all of them.</p></header>
      <SleepNote />
      {Object.values(s.devices).map(d => (
        <section className="device-row" key={d.id}>
          <header><Icon name={d.icon} size={20} /><div><h2><button type="button" onClick={() => openView('device', d.id)}>{d.name}</button></h2><p>{d.note}<br />{d.os}</p></div></header>
          <div><h3>Sessions</h3><SessionList device={d.id} onOpen={id => openView('session', id)} /></div>
          <div className="device-side"><h3>Plan limits</h3><Plans device={d} />{d.schedules.length > 0 && <><h3>Schedules</h3><Schedules device={d} /></>}</div>
        </section>
      ))}
      <section className="device-row new-device">
        <header><Icon name="plus" size={20} /><div><h2>Add a device</h2><p>Your sessions there show up here.</p></div></header>
        <div><h3>In your SSH settings</h3>{left.length ? <ul className="session-list plain">{left.map(({ id, name }) => <li key={id}><Icon name="server" size={16} /><span><b>{name}</b><small>Uses your existing key</small></span><Btn onClick={() => addDevice(id)}>Add</Btn></li>)}</ul> : <p className="none">All added.</p>}</div>
        <div className="device-side pair-side"><Code size={84} /><div><h3>A phone</h3><p>Point its camera at this code.</p></div></div>
      </section>
    </div>
  )
}

export function DeviceView({ id }) {
  const s = useStore()
  const device = s.devices[id]
  const [asked, setAsked] = useState(false)
  if (!device) return <DevicesView />
  return (
    <div className="page device">
      <header className="page-head">
        <button type="button" className="crumb" onClick={() => openView('devices')}><Icon name="back" size={14} />Devices</button>
        <h1>{device.name}</h1><p className="lead">{device.note}, {device.os}</p>
      </header>
      {device.here && <SleepNote />}
      <div className="device-cols">
        <section><h2>Sessions</h2><SessionList device={id} onOpen={x => openView('session', x)} /></section>
        <div>
          <section><h2>Plan limits</h2><Plans device={device} />{device.plans.some(p => p.shared) && <p className="fine">Shared with your other devices, because they use the same sign-in.</p>}</section>
          <section><h2>Schedules</h2><Schedules device={device} />{device.id === 'server' && <p className="fine">If build-server is offline, Geni’s checks run on Work laptop.</p>}</section>
          <section><h2>What your phone can do</h2><Access /><p className="fine">Applies to all your devices.</p></section>
          {!device.here && <section><h2>Remove</h2><p className="fine">Agents on {device.name} keep running. They leave this list.{device.id === 'server' ? ' Geni’s checks move to Work laptop.' : ''}</p>{asked ? <div className="actions"><Btn onClick={() => setAsked(false)}>Keep it</Btn><Btn kind="danger" onClick={() => { removeDevice(id); openView('devices'); toast(`Removed ${device.name} from Togle.`) }}>Remove {device.name}</Btn></div> : <Btn onClick={() => setAsked(true)}>Remove from Togle</Btn>}</section>}
        </div>
      </div>
    </div>
  )
}

const RULES = {
  mail: ['Mail and messages', ['Read', 'Draft', 'Send'], ['Sorts and summarizes.', 'Also writes replies. You press Send.', 'Also sends routine replies. You can undo for 10 seconds.']],
  calendar: ['Calendar', ['Read', 'Suggest', 'Book'], ['Shows events and writes briefs.', 'Also finds times. You send the invite.', 'Also accepts and moves meetings that fit your rules.']],
  agents: ['Agents', ['Always ask', 'Safe commands', 'Most commands'], ['Every command needs your answer.', 'Reading files and running tests need no answer.', 'Only commands that delete, publish or spend need your answer.']]
}
export function SettingsView() {
  const s = useStore()
  const [more, setMore] = useState(false)
  const done = s.setup.stage === 'done'
  const server = s.devices.server && isReady(s, 'server')
  const accounts = [
    { id: 'work', rows: [['email', 'Mail and calendar', 'Through Claude Code'], ['slack', 'Slack', 'Through Claude Code'], ['github', 'GitHub', 'Through Codex'], ['jira', 'Jira', 'Through Claude Code']] },
    { id: 'personal', rows: [['email', 'Mail', 'Through Codex'], ['calendar', 'Calendar', s.setup.google ? 'Signed in with Google' : 'Not signed in']] }
  ]
  return (
    <div className="page settings">
      <header className="page-head"><h1>Settings</h1><p className="lead">You can also ask Geni to change any of these.</p></header>
      {!done ? <section><h2>Your accounts</h2><p className="none">Nothing is connected yet.</p><Btn icon="spark" onClick={offerSetup}>Set up with Geni</Btn></section> : <section><h2>Your accounts</h2>
        <div className="accounts">{accounts.map(a => <div key={a.id}><h3><Account id={a.id} /></h3><ul>{a.rows.map(([icon, name, how]) => <li key={name}><Icon name={icon} size={15} /><b>{name}</b><small>{how}</small></li>)}</ul></div>)}</div>
        <Btn icon="plus" onClick={() => setMore(!more)}>Connect another account</Btn>
        {more && <div className="more-accounts">{['Google', 'Microsoft', 'Calendars on your phone'].map(n => <Btn key={n} onClick={() => { setMore(false); toast(n.startsWith('Cal') ? 'In the app, your phone asks for access to its calendars.' : `In the app, ${n}’s sign-in page opens in your browser.`) }}>{n}</Btn>)}</div>}
      </section>}
      <section><h2>What Geni may do without asking</h2>
        <ul className="rules">{Object.entries(RULES).map(([id, [name, options, text]]) => <li key={id}><div><h3>{name}</h3><p>{text[s.rules[id]]}</p></div><Segmented small label={name} value={s.rules[id]} options={options.map((o, i) => [i, o])} onChange={v => put({ rules: { ...s.rules, [id]: v } })} /></li>)}</ul>
        {done && s.nina === 'ask' && <div className="earned"><p>You sent 9 of the last 9 test results to Nina without changing a word. Should Geni send those on its own?</p><div className="actions"><Btn onClick={() => put({ nina: 'yes' })}>Yes, for test results to Nina</Btn><Btn kind="quiet" onClick={() => put({ nina: 'no' })}>Keep asking</Btn></div></div>}
        {s.nina === 'yes' && <p className="good"><Icon name="check" size={15} />Geni sends test results to Nina by itself. Everything else still waits for you. <button type="button" className="link" onClick={() => put({ nina: 'ask' })}>Undo</button></p>}
      </section>
      <section><h2>Where Geni runs</h2><ol className="hosts">{server && <li><Icon name="server" size={16} /><b>build-server</b><small>First choice, because it never sleeps</small></li>}<li><Icon name="monitor" size={16} /><b>Work laptop</b><small>{server ? 'When build-server is offline' : 'Checks pause when it sleeps'}</small></li></ol><p className="fine">Uses your Codex Work plan, because Togle can see how much of it is left.</p></section>
      <section><h2>Terminal</h2><ul className="rules"><li><div><h3>Text size</h3><p>{s.font} px{s.font === 13 && ', from Windows Terminal'}</p></div><div className="stepper"><Btn aria-label="Smaller text" disabled={s.font <= 11} onClick={() => put({ font: s.font - 1 })}>A−</Btn><Btn aria-label="Bigger text" disabled={s.font >= 18} onClick={() => put({ font: s.font + 1 })}>A+</Btn></div></li>
        <li><div><h3>Appearance</h3><p>The terminal keeps its own colors.</p></div><Segmented small label="Appearance" value={s.theme} options={[['dark', 'Dark'], ['light', 'Light']]} onChange={theme => put({ theme })} /></li></ul></section>
      {done && <section><h2>Setup</h2><ul className="rules"><li><div><h3>Undo setup</h3><p>Disconnects your mail, calendars and other computers. They stay as they are.</p></div><Btn onClick={reset}>Undo setup</Btn></li></ul></section>}
    </div>
  )
}
