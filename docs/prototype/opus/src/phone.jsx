import { useRef, useState } from 'react'
import { DAYS, NOW, TODAY, ago, clock, heading } from './data'
import { Agent, Geni, Icon, Mark, agentName, stateWord } from './icons'
import { Account, Btn, NotYet, Segmented, Toasts } from './parts'
import { Lead, Queue } from './today'
import { Thread, ThreadGroups } from './inbox'
import { EventDetail, FindTime } from './calendar'
import { Access, GeniBody, AskField, ask } from './geni'
import { Plans, Schedules, SessionList } from './devices'
import { AgentLog, AskHere, Changes, tell } from './terminal'
import { eventsOn, findTime, isReady, nextEvent, openPhone, phone, put, useStore, waiting } from './store'

const TABS = [['today', 'Today', 'today'], ['inbox', 'Inbox', 'inbox'], ['geni', 'Geni'], ['calendar', 'Calendar', 'calendar'], ['devices', 'Devices', 'server']]

function Top({ title, back }) {
  return <header className="ph-top"><button type="button" onClick={back} aria-label="Back"><Icon name="back" size={20} /></button><b>{title}</b></header>
}
function TodayTab() {
  const s = useStore()
  const n = waiting(s).length
  const next = nextEvent(s)
  return (
    <div className="ph-page">
      <h1>{heading(n)}</h1><Lead short />
      {s.queue.length > 0 ? <Queue where="phone" /> : <div className="clear"><h2>You’re done for now</h2><p>Your phone stays quiet until an agent stops or a person needs an answer.</p></div>}
      {next && <button type="button" className="ph-next" onClick={() => openPhone('calendar', { kind: 'event', id: next.id })}><span className="ph-time"><b>{clock(next.start, true)}</b><small>in {ago(next.start - NOW)}</small></span><span><b>{next.title}</b><small>{next.brief ? 'Brief is ready' : <Account id={next.account} />}</small></span><Icon name="chevron" /></button>}
    </div>
  )
}
function InboxTab() {
  const s = useStore()
  return (
    <div className="ph-page"><h1>Inbox</h1>
      <Segmented label="Accounts" value={s.filter} onChange={filter => put({ filter })} options={[['all', 'All'], ['work', <Account key="w" id="work" />], ['personal', <Account key="p" id="personal" />]]} />
      <ThreadGroups onOpen={id => openPhone('inbox', { kind: 'thread', id })} />
    </div>
  )
}
function CalendarTab() {
  const s = useStore()
  const [day, setDay] = useState(TODAY)
  const list = eventsOn(s, day)
  return (
    <div className="ph-page"><h1>{DAYS[day].long}</h1>
      <div className="ph-days" role="group" aria-label="Day">{DAYS.map((d, i) => <button type="button" key={i} aria-pressed={i === day} onClick={() => setDay(i)}><small>{d.short}</small><b>{d.date}</b></button>)}</div>
      <ul className="agenda">{list.map(e => {
        const clash = list.some(o => o.id !== e.id && o.start < e.start + e.len && e.start < o.start + o.len)
        return <li key={e.id}><button type="button" data-account={e.account} onClick={() => openPhone('calendar', { kind: 'event', id: e.id })}><span className="ph-time"><b>{clock(e.start, true)}</b><small>{e.len} min</small></span><span><b>{e.title}</b><small><Account id={e.account} />{clash && <em>Overlap</em>}{e.brief && <em className="ok">Brief ready</em>}</small></span></button></li>
      })}{!list.length && <li className="none">No meetings.</li>}</ul>
      <Btn kind="primary big wide" icon="search" onClick={() => findTime(undefined, 'phone')}>Find a time</Btn>
    </div>
  )
}
function DevicesTab() {
  const s = useStore()
  return (
    <div className="ph-page"><h1>Devices</h1>
      {Object.values(s.devices).map(d => <section key={d.id} className="ph-device"><h2><button type="button" onClick={() => openPhone('devices', { kind: 'device', id: d.id })}><Icon name={d.icon} />{d.name}<small>{d.here ? 'Online' : d.note}</small><Icon name="chevron" size={15} /></button></h2><SessionList device={d.id} onOpen={id => openPhone('devices', { kind: 'session', id })} /></section>)}
    </div>
  )
}
function DevicePage({ id }) {
  const device = useStore().devices[id]
  return <div className="ph-page"><h1>{device.name}</h1><p className="lead">{device.here ? 'Online' : device.note}, {device.os}</p>
    <h2>Sessions</h2><SessionList device={id} onOpen={x => openPhone('devices', { kind: 'session', id: x, from: { kind: 'device', id } })} />
    <h2>Plan limits</h2><Plans device={device} /><h2>Schedules</h2><Schedules device={device} /><h2>What this phone can do</h2><Access where="phone" /></div>
}
const KEYS = ['Esc', 'Tab', 'Ctrl', '↑', '↓', '/', '|', '~']
function SessionPage({ page }) {
  const s = useStore()
  const session = s.sessions[page.id]
  const [tab, setTab] = useState(page.tab ?? 'terminal')
  const [text, setText] = useState('')
  const [held, setHeld] = useState(null)
  const input = useRef(null)
  const press = key => {
    if (key === 'Ctrl') return setHeld(held ? null : 'Ctrl')
    setHeld(null)
    if (key === 'Esc') setText('')
    else if (key === '↑') setText(session.log.findLast(r => r[0] === 'you')?.[1] ?? '')
    else if (['/', '|', '~'].includes(key)) setText(text + key)
    input.current?.focus({ preventScroll: true })
  }
  const go = e => { e.preventDefault(); tell(session.id, text); setText('') }
  return (
    <div className="ph-session">
      <div className="ph-session-head">
        <p><Mark kind={session.state} />{stateWord(session.state)}<i>·</i>{s.devices[session.device].name}<i>·</i><Agent id={session.agent} /></p>
        <Segmented label="View" value={tab} onChange={setTab} options={[['terminal', 'Terminal'], ['changes', 'Changes']]} />
      </div>
      {tab === 'changes' ? <Changes session={session} where="phone" /> : <>
        <div className="term agent-term" data-agent={session.agent}><AgentLog session={session} />{session.state === 'working' && <div className="t-busy"><Mark kind="working" />{session.line}</div>}</div>
        <AskHere session={session} />
        {s.access === 'full' && <div className="ph-keys" role="toolbar" aria-label="Terminal keys">{KEYS.map(k => <button type="button" key={k} aria-pressed={k === 'Ctrl' ? held === 'Ctrl' : undefined} onClick={() => press(k)}>{k}</button>)}</div>}
        <form className="ask-field" onSubmit={go}><input ref={input} value={text} onChange={e => setText(e.target.value)} placeholder={s.access === 'see' ? 'This phone can only read' : `Message ${agentName(session.agent)}`} disabled={s.access === 'see'} aria-label="Message" /><button type="submit" aria-label="Send" disabled={!text.trim()}><Icon name="send" /></button></form>
      </>}
    </div>
  )
}
function GeniTab() {
  const s = useStore()
  const { listening } = s.phone
  const start = () => phone({ listening: true })
  const end = () => { if (listening) { phone({ listening: false }); ask('Find 30 min with Maya', 'phone') } }
  return (
    <div className="ph-geni">
      <div className="ph-page">{s.setup.stage === 'done' ? <GeniBody where="phone" /> : <p>Finish setup on your computer first.</p>}</div>
      <div className="ph-talk">
        {listening && <p>“Find 30 minutes with Maya…”</p>}
        <div><AskField where="phone" placeholder="Ask Geni" />
          <button type="button" className="talk" data-on={listening || undefined} aria-label="Hold to talk" onPointerDown={start} onPointerUp={end} onPointerLeave={end} onKeyDown={e => { if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) { e.preventDefault(); start() } }} onKeyUp={e => { if (e.key === ' ' || e.key === 'Enter') end() }}><Icon name="mic" size={20} /></button></div>
        <small>{listening ? 'Let go to send' : 'Hold the microphone to talk'}</small>
      </div>
    </div>
  )
}
function Pair() {
  const s = useStore()
  const [seen, setSeen] = useState(false)
  const scan = () => { setSeen(true); setTimeout(() => phone({ paired: true, tab: 'today', page: null }), 1100) }
  const ready = s.setup.stage === 'done'
  return (
    <div className="ph-pair">
      <Geni size={44} />
      <h1>{seen ? 'Connected to Work laptop' : 'Scan the code on your computer'}</h1>
      <p>{seen ? 'Your list, inbox and calendar are on their way.' : ready ? 'Togle shows it when setup is done.' : 'It appears in Togle on your computer after setup.'}</p>
      <div className="viewfinder" data-seen={seen || undefined}><i /><i /><i /><i />{seen && <Icon name="check" size={40} />}</div>
      <Btn kind="primary big wide" onClick={scan} disabled={!ready || seen}>{ready ? 'Scan' : 'Waiting for your computer'}</Btn>
      <p className="fine">No account to create. The code pairs the two devices directly.</p>
    </div>
  )
}

export function Phone() {
  const s = useStore()
  const { tab, page: asked, paired } = s.phone
  // A computer or a meeting can go away while the phone shows it.
  const found = { session: s.sessions[asked?.id], device: s.devices[asked?.id], event: s.events.find(e => e.id === asked?.id) }
  const page = asked && asked.kind in found && !found[asked.kind] ? null : asked
  const n = waiting(s).length
  const back = () => openPhone(tab, page?.from ?? null)
  const title = page && { thread: 'Inbox', event: 'Calendar', find: 'Calendar', device: 'Devices', session: s.sessions[page.id]?.title }[page.kind]
  return (
    <div className="phone" data-read={s.access === 'see' || undefined}>
      <div className="ph-status" aria-hidden="true"><b>9:15</b><span><i /><i /><i /></span></div>
      {!paired ? <Pair /> : <>
        {page && <Top title={title} back={back} />}
        {s.access === 'see' && <p className="ph-read"><Icon name="lock" size={13} />This phone can only read.</p>}
        <div className="ph-body" key={tab + (page?.kind ?? '') + (page?.id ?? '')}>
          {!page && tab === 'today' && <TodayTab />}
          {!page && tab === 'inbox' && (isReady(s, 'inbox') ? <InboxTab /> : <NotYet part="inbox" />)}
          {!page && tab === 'calendar' && (isReady(s, 'calendar') ? <CalendarTab /> : <NotYet part="calendar" />)}
          {!page && tab === 'devices' && <DevicesTab />}
          {!page && tab === 'geni' && <GeniTab />}
          {page?.kind === 'thread' && <div className="ph-page"><Thread thread={s.threads[page.id]} where="phone" /></div>}
          {page?.kind === 'event' && <div className="ph-page"><EventDetail event={found.event} where="phone" /></div>}
          {page?.kind === 'find' && <div className="ph-page">{s.find ? <FindTime where="phone" /> : <p>Booked.</p>}</div>}
          {page?.kind === 'device' && <DevicePage id={page.id} />}
          {page?.kind === 'session' && <SessionPage page={page} />}
        </div>
        <nav className="ph-tabs" aria-label="Togle on the phone">
          {TABS.map(([id, name, icon]) => <button type="button" key={id} aria-current={tab === id ? 'page' : undefined} onClick={() => openPhone(id)}>{id === 'geni' ? <Geni size={26} /> : <Icon name={icon} size={21} />}{id === 'today' && n > 0 && <em>{n}</em>}<span>{name}</span></button>)}
        </nav>
        <Toasts where="phone" />
      </>}
    </div>
  )
}
