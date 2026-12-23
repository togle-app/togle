import { useEffect, useRef, useState } from 'react'
import { NOW, ago, clock, heading, plural, range } from './data'
import { Agent, Icon, Mark, agentName, stateWord } from './icons'
import { Btn } from './parts'
import { QueueBody, describe } from './queue'
import { History } from './geni'
import { nextEvent, openView, put, startSession, toast, useStore, waiting } from './store'

/** The sentence under the title: who is blocked, and what comes next. */
export function Lead({ short }) {
  const s = useStore()
  const stopped = waiting(s).filter(q => q.kind === 'approval').length
  const working = Object.values(s.sessions).filter(x => x.state === 'working').length
  const next = nextEvent(s)
  const lead = stopped ? `${plural(stopped, 'agent is', 'agents are')} stopped until you answer.` : `${plural(working, 'agent is', 'agents are')} working.`
  return <p className="lead">{lead} {next && (short ? `${next.title} at ${clock(next.start, true)}.` : `${next.title} starts in ${ago(next.start - NOW)}.`)}</p>
}

// ---- The day: your meetings, and what each device is doing ----
const FROM = 8 * 60
const TO = 19 * 60
const x = minutes => (Math.max(FROM, Math.min(TO, minutes)) - FROM) / (TO - FROM) * 100 + '%'
const HOURS = [8, 10, 12, 14, 16, 18]

export function DayTrack() {
  const s = useStore()
  const [tip, setTip] = useState(null)
  const box = useRef(null)
  const show = (e, title, text) => {
    const at = e.currentTarget.getBoundingClientRect()
    const frame = box.current.getBoundingClientRect()
    const scale = frame.width / box.current.offsetWidth
    setTip({ title, text, left: Math.min((at.left - frame.left) / scale, box.current.offsetWidth - 230), top: (at.bottom - frame.top) / scale + 6 })
  }
  const hide = () => setTip(null)
  const hover = (title, text) => ({ onMouseEnter: e => show(e, title, text), onFocus: e => show(e, title, text), onMouseLeave: hide, onBlur: hide })
  const meetings = s.events.filter(e => e.day === 2).sort((a, b) => a.start - b.start)
  const clash = meetings.filter((e, i) => meetings.some((o, j) => j !== i && o.start < e.start + e.len && e.start < o.start + o.len))
  return (
    <section className="track-box" ref={box} aria-label="Your day and your devices">
      <div className="track-hours" aria-hidden="true"><span /><div>{HOURS.map(h => <i key={h} style={{ left: x(h * 60) }}>{h % 12 || 12}{h === 8 ? ' AM' : h === 12 ? ' PM' : ''}</i>)}<b style={{ left: x(NOW) }}>{clock(NOW, true)}</b></div></div>
      <div className="lane you">
        <button type="button" onClick={() => openView('calendar')}><Icon name="calendar" size={14} />You</button>
        <div className="lane-line">
          {meetings.map(e => {
            const doubled = clash.includes(e)
            const next = meetings.find(o => o.start > e.start)
            return (
              <button type="button" key={e.id} className="meet" data-account={e.account} data-low={doubled && clash.indexOf(e) > 0 || undefined} style={{ left: x(e.start), width: `max(8px, ${e.len / (TO - FROM) * 100}%)` }}
                aria-label={`${e.title}, ${range(e.start, e.len)}`} onClick={() => openView('calendar', e.id)} {...hover(e.title, `${range(e.start, e.len)}. ${e.account === 'work' ? 'Work' : 'Personal'}`)}>
                {!doubled && <span style={{ '--room': ((next?.start ?? TO) - e.start) / (TO - FROM) }}>{e.title}</span>}
              </button>
            )
          })}
          {clash.length > 0 && <button type="button" className="clash-note" style={{ left: x(clash[0].start) }} onClick={() => { put({ open: 'overlap' }); hide() }}><i />Overlap at {clock(clash[0].start, true)}</button>}
        </div>
      </div>
      {Object.values(s.devices).map(device => {
        const list = Object.values(s.sessions).filter(t => t.device === device.id)
        const count = state => list.filter(t => t.state === state).length
        const words = [count('waiting') && `${count('waiting')} waiting for you`, count('working') && `${count('working')} working`, count('review') && `${count('review')} to review`].filter(Boolean)
        return (
          <div className="lane" key={device.id}>
            <button type="button" onClick={() => openView('device', device.id)}><Icon name={device.icon} size={14} />{device.name}</button>
            <div className="lane-line">
              {list.slice(0, 4).map((t, i) => {
                const end = t.stopped ?? t.ended ?? NOW
                const top = 50 + (i - (Math.min(list.length, 4) - 1) / 2) * 24
                return <span key={t.id} style={{ '--top': top + '%' }}>
                  <button type="button" className="run" data-state={t.state} style={{ left: x(t.since), width: `max(6px, ${(end - Math.max(FROM, t.since)) / (TO - FROM) * 100}%)` }} aria-label={`${t.title}: ${stateWord(t.state)}`} onClick={() => openView('session', t.id)}
                    {...hover(t.title, `${agentName(t.agent)}, since ${clock(t.since)}. ${stateWord(t.state)}.`)} />
                  {t.stopped && <button type="button" tabIndex={-1} className="run stop" style={{ left: x(t.stopped), width: `max(8px, ${(NOW - t.stopped) / (TO - FROM) * 100}%)` }} aria-label={`${t.title}, waiting for you`} onClick={() => openView('session', t.id)} {...hover(t.title, `Waiting for you for ${ago(NOW - t.stopped)}.`)} />}
                </span>
              })}
              <span className="lane-words" style={{ left: x(NOW) }}>{words.map((w, i) => <span key={i} data-wait={w.includes('waiting') || undefined}>{w}</span>)}{!words.length && <span>{list.length ? 'All done' : 'Nothing running'}</span>}</span>
              {device.schedules.filter(j => j.at && j.on).map(j => <button type="button" key={j.id} className="plan-job" style={{ left: x(j.at) }} onClick={() => openView('device', device.id)} {...hover(j.title, `${j.when}, on ${device.name}`)}><Icon name="clock" size={11} />{j.title}</button>)}
            </div>
          </div>
        )
      })}
      <div className="now-line" aria-hidden="true"><i style={{ left: x(NOW) }} /></div>
      <ul className="legend"><li><i className="k-work" />Work</li><li><i className="k-personal" />Personal</li><li><i className="k-run" />Agent working</li><li><i className="k-wait" />Waiting for you</li><li><i className="k-end" />Finished</li></ul>
      {tip && <div className="tip" role="tooltip" style={{ left: tip.left, top: tip.top }}><b>{tip.title}</b><span>{tip.text}</span></div>}
    </section>
  )
}

function Todos() {
  const s = useStore()
  const [text, setText] = useState('')
  const [open, setOpen] = useState(null)
  const [done, setDone] = useState([])
  const home = t => s.devices[t.device] ?? s.devices.laptop
  const start = (t, device) => {
    const id = startSession({ ...t, device: device.id, todo: t.id })
    setOpen(null)
    toast(`“${t.title}” started on ${device.name}.`, { view: ['session', id] })
  }
  const add = e => { e.preventDefault(); if (text.trim()) put(st => ({ todos: [...st.todos, { id: 'own' + Date.now(), title: text.trim(), project: 'storefront', device: 'laptop', agent: 'claude', why: 'The project is on this computer.' }] })); setText('') }
  return (
    <section className="side-block">
      <h2>To do</h2>
      <ul className="todos">
        {s.todos.map(t => (
          <li key={t.id} data-done={done.includes(t.id) || undefined}>
            <div>
              <input type="checkbox" aria-label={t.title} checked={done.includes(t.id)} onChange={() => setDone(done.includes(t.id) ? done.filter(d => d !== t.id) : [...done, t.id])} />
              <span>{t.title}</span>
              {t.agent && !done.includes(t.id) && <Btn kind="small" aria-expanded={open === t.id} onClick={() => setOpen(open === t.id ? null : t.id)}>Start</Btn>}
            </div>
            {open === t.id && (
              <div className="start">
                <p><Agent id={t.agent} />{agentName(t.agent)} on {home(t).name}. {s.devices[t.device] ? t.why : ''}</p>
                <div className="actions"><Btn kind="primary small" onClick={() => start(t, home(t))}>Start</Btn>
                  {Object.values(s.devices).filter(d => d.id !== home(t).id).slice(0, 2).map(d => <Btn key={d.id} kind="small" onClick={() => start(t, d)}>{d.name}</Btn>)}</div>
              </div>
            )}
          </li>
        ))}
      </ul>
      <form onSubmit={add}><Icon name="plus" size={15} /><input value={text} onChange={e => setText(e.target.value)} placeholder="Add a to-do" aria-label="Add a to-do" /></form>
    </section>
  )
}

export function Queue({ where }) {
  const s = useStore()
  const list = useRef(null)
  return (
    <ol className="queue" ref={list}>
      {s.queue.map(item => {
        const d = describe(item, s)
        if (item.done) return <li key={item.id} className="qdone"><Mark kind="done" /><span>{item.done}</span></li>
        const open = s.open === item.id
        return (
          <li key={item.id} className="qitem" data-open={open || undefined} data-risk={d.risk || undefined}>
            <div className="qhead">
              <button type="button" className="qrow" aria-expanded={open} onClick={() => put({ open: open ? null : item.id })}>
                {d.icon}<span className="qtext"><b>{d.title}</b><small>{d.place}</small></span><time>{d.when}</time>
              </button>
              {!open && d.quick && <Btn kind="small" onClick={d.quick.run}>{d.quick.label}</Btn>}
            </div>
            {open && <QueueBody item={item} where={where} />}
          </li>
        )
      })}
    </ol>
  )
}

export function Today() {
  const s = useStore()
  const items = waiting(s)
  useEffect(() => {
    const key = e => {
      if (e.target.closest('input, textarea, select') || e.ctrlKey || e.metaKey || e.altKey) return
      const list = waiting(s)
      const at = list.findIndex(q => q.id === s.open)
      if (e.key === 'j' || e.key === 'k') {
        const next = list[Math.max(0, Math.min(list.length - 1, at + (e.key === 'j' ? 1 : -1)))]
        if (next) { put({ open: next.id }); document.querySelector('.desk .qitem[data-open]')?.scrollIntoView({ block: 'nearest' }) }
      }
      if (e.key === 'Enter' && !e.target.closest('button')) document.querySelector('.desk .qitem[data-open] [data-main]')?.click()
    }
    addEventListener('keydown', key)
    return () => removeEventListener('keydown', key)
  }, [s])
  return (
    <div className="page today">
      <header className="page-head"><h1>{heading(items.length)}</h1><Lead /></header>
      <DayTrack />
      <div className="today-cols">
        <section aria-label="Needs you">
          {s.queue.length > 0 ? <Queue where="desktop" /> : (
            <div className="clear"><h2>You’re done for now</h2><p>Togle will tell you when an agent stops or a person needs an answer.</p><div className="actions"><Btn icon="calendar" onClick={() => openView('calendar', 'design')}>Read the 10:00 brief</Btn><Btn icon="terminal" onClick={() => openView('session', 'exports')}>Back to the terminal</Btn></div></div>
          )}
        </section>
        <div className="today-side">
          <Todos />
          <section className="side-block"><h2>Done today</h2><History s={s} limit={5} where="desktop" /></section>
        </div>
      </div>
    </div>
  )
}
