import { ACCOUNTS, BRIEF, DAYS, LENGTHS, NOW, PEOPLE, TODAY, ago, clock, range } from './data'
import { Geni, Icon } from './icons'
import { Account, Btn, IconBtn, Pick } from './parts'
import { answer, eventsOn, findTime, follow, invite, messageOf, openView, put, setFind, slotOf, slotsOf, toast, toggleAccount, useStore } from './store'

const FROM = 8 * 60
const TO = 19 * 60
const at = minutes => (minutes - FROM) / (TO - FROM) * 100 + '%'

/** Events that share a time stand side by side. */
function columns(list) {
  return list.map(e => {
    const group = list.filter(o => o.start < e.start + e.len && e.start < o.start + o.len)
    return { ...e, of: group.length, col: group.indexOf(e) }
  })
}
function Week() {
  const s = useStore()
  const { find } = s
  return (
    <div className="week">
      <div className="week-days"><span />{DAYS.map((d, i) => <div key={i} data-today={i === TODAY || undefined}>{d.short} <b>{d.date}</b></div>)}</div>
      <div className="week-grid">
        <div className="week-hours" aria-hidden="true">{Array.from({ length: 11 }, (_, i) => <span key={i} style={{ top: at(FROM + i * 60) }}>{(8 + i) % 12 || 12} {8 + i < 12 ? 'AM' : 'PM'}</span>)}</div>
        {DAYS.map((d, i) => (
          <div className="week-col" key={i} data-past={i < TODAY || undefined} data-today={i === TODAY || undefined}>
            {columns(eventsOn(s, i)).map(e => (
              <button type="button" key={e.id} className="event" data-account={e.account} data-short={e.len < 25 || undefined} data-clash={e.of > 1 || undefined} aria-pressed={s.event === e.id && !find} title={e.title} aria-label={`${e.title}, ${d.long} ${range(e.start, e.len)}, ${ACCOUNTS[e.account].name}`}
                style={{ top: at(e.start), height: e.len / (TO - FROM) * 100 + '%', left: e.col / e.of * 100 + '%', width: 100 / e.of + '%' }} onClick={() => { put({ find: null }); openView('calendar', e.id) }}>
                <b>{e.title}</b>{e.len >= 40 && <small>{clock(e.start, true)}</small>}
              </button>
            ))}
            {find && slotsOf(s).filter(x => x.day === i).map(x => (
              <button type="button" key={x.id} className="slot" aria-pressed={!PEOPLE[find.who].calendar || slotOf(s).id === x.id} style={{ top: at(x.start), height: x.len / (TO - FROM) * 100 + '%' }} onClick={() => setFind({ pick: x.id })}>{clock(x.start, true)}</button>
            ))}
            {i === 4 && s.keepFree && <p className="kept" style={{ top: at(900), height: 180 / (TO - FROM) * 100 + '%' }}>Kept free</p>}
            {i === TODAY && <i className="week-now" style={{ top: at(NOW) }} aria-hidden="true" />}
          </div>
        ))}
      </div>
    </div>
  )
}

/** `all` offers every time, for someone whose calendar Geni can't see. */
function Times({ all }) {
  const s = useStore()
  return (
    <ul className="times" {...(all ? {} : { role: 'radiogroup', 'aria-label': 'Free times' })}>
      {slotsOf(s).map(x => {
        const text = <><b>{x.day === TODAY ? 'Today' : DAYS[x.day].long}, {clock(x.start)}</b><small>{x.why}</small></>
        return <li key={x.id}>{all ? <div>{text}</div> : <button type="button" role="radio" aria-checked={slotOf(s).id === x.id} onClick={() => setFind({ pick: x.id })}>{text}</button>}</li>
      })}
    </ul>
  )
}
const NAMES = Object.keys(PEOPLE)
export function FindTime({ where }) {
  const s = useStore()
  const { who, move, length, title } = s.find
  const person = PEOPLE[who]
  const slot = slotOf(s)
  const book = () => { const id = invite(); if (where === 'phone') follow('phone', 'calendar', id) }
  return (
    <div className="find">
      <header><Geni size={20} />
        <h2>{move ? 'Another time' : <><Pick options={LENGTHS.map(l => l[1])} value={LENGTHS.findIndex(l => l[0] === length)} onChange={i => setFind({ length: LENGTHS[i][0] })} /> with <Pick options={NAMES} value={NAMES.indexOf(who)} onChange={i => findTime(NAMES[i], where, { length })} /></>}</h2>
        <IconBtn name="close" size={15} label="Stop looking" onClick={() => setFind(null)} /></header>
      {!slot ? <p>I checked Work and Personal. Nothing that long is free this week. Try a shorter meeting.</p> : <>
      <p>I checked Work and Personal. {move ? 'Everyone in this meeting is free at these times.' : person.calendar ? 'You’re both free at these times.' : `You’re free at these times. I can’t see ${who}’s calendar, so ${who} picks one.`}</p>
      <Times all={!person.calendar} />
      {!move && <div className="invite">
        {person.calendar && <label>Title<input value={title ?? person.title} onChange={e => setFind({ title: e.target.value })} /></label>}
        <label>{person.calendar ? 'Note' : 'Message'}<textarea rows={3} value={messageOf(s)} onChange={e => setFind({ note: e.target.value })} /></label>
        <p className="fine">{person.calendar ? <>From Work, to {who}. {slot.day === TODAY ? 'Today' : DAYS[slot.day].long}, {range(slot.start, slot.len)}, with a video link.</> : `From Personal, to ${who}. When ${who} picks a time, it goes on your calendar.`}</p>
      </div>}
      <div className="actions"><Btn kind="primary" onClick={book}>{move ? 'Move the meeting' : person.calendar ? `Invite ${who}` : `Send ${who} these times`}</Btn></div></>}
    </div>
  )
}

export function EventDetail({ event, where }) {
  const s = useStore()
  if (!event) return null
  const day = DAYS[event.day]
  const later = event.day > TODAY || event.day === TODAY && event.start > NOW
  const clash = s.events.find(e => e.id !== event.id && e.day === event.day && e.start < event.start + event.len && event.start < e.start + e.len)
  const open = s.queue.some(q => q.id === 'overlap' && !q.done)
  const asked = s.queue.find(q => q.id === 'overlap')?.done
  return (
    <div className="event-detail">
      <header>
        <h2>{event.title}</h2>
        <p><Account id={event.account} /><i>·</i>{event.day === TODAY ? 'Today' : day.long}, {range(event.start, event.len)}</p>
        {event.with && <p className="with"><Icon name="people" size={15} />{event.with.join(', ')}</p>}
      </header>
      {clash && (
        <div className="clash-box">
          <p>Overlaps {clash.title} ({ACCOUNTS[clash.account].name}).{asked ? ' ' + asked : ''}</p>
          {open && <div className="actions"><Btn kind="primary" onClick={() => answer('overlap', 'ask')}>Ask Leo for 4:30 PM</Btn><Btn onClick={() => answer('overlap', 'keep')}>Keep both</Btn></div>}
        </div>
      )}
      {event.brief && (
        <div className="brief">
          <h3>You decide</h3>
          <p className="decide">{BRIEF.decide}</p>
          <h3>Since yesterday’s sync</h3>
          <ul>{BRIEF.since.map(x => <li key={x.text}><p>{x.text}</p><button type="button" className="link" onClick={() => x.session ? follow(where, 'session', x.session) : follow(where, 'inbox', x.thread)}>{x.from}</button></li>)}</ul>
          <p className="live-tests">{s.sessions.exports.tests.pass} of 48 date checks pass{s.sessions.exports.tests.pass < 48 ? ', one is running' : ''}.</p>
          <h3>Still open</h3>
          <p>{BRIEF.open}</p>
        </div>
      )}
      {event.notes && (
        <div className="brief">
          <h3>Decided</h3><p>Exports use the workspace time zone, and UTC when none is set.</p>
          <h3>Who does what</h3>
          <ul><li><p>You finish the fix.</p><button type="button" className="link" onClick={() => follow(where, 'session', 'exports')}>Claude Code is on it, {s.sessions.exports.tests.pass} of 48 tests pass</button></li>
            <li><p>Maya confirms the release date.</p><button type="button" className="link" onClick={() => follow(where, 'inbox', 'maya')}>Maya wrote this morning</button></li></ul>
        </div>
      )}
      {later && event.brief && <div className="actions">{event.day === TODAY && <Btn kind="primary" onClick={() => toast(`Togle opens the call at ${clock(event.start, true)} and offers to take notes.`)}>Join at {clock(event.start, true)}</Btn>}<Btn onClick={() => findTime('Maya', where, { move: event.id, length: event.len })}>Find another time</Btn></div>}
      {event.brief && event.day === TODAY && <p className="fine">Starts in {ago(event.start - NOW)}. Afterwards Geni writes the notes on this computer and asks before anything goes out.</p>}
      {later && !event.brief && !clash && event.account === 'work' && (s.briefs.includes(event.id)
        ? <p className="fine">Geni writes a brief 15 minutes before it starts. <button type="button" className="link" onClick={() => put({ briefs: s.briefs.filter(id => id !== event.id) })}>Undo</button></p>
        : <div className="actions"><Btn icon="spark" onClick={() => put({ briefs: [...s.briefs, event.id] })}>Write a brief for this</Btn></div>)}
    </div>
  )
}

export function Calendar() {
  const s = useStore()
  const event = s.events.find(e => e.id === s.event)
  return (
    <div className="calendar">
      <header className="calendar-head">
        <h1>January 11 to 15</h1>
        <div className="account-toggles" role="group" aria-label="Calendars">{Object.keys(ACCOUNTS).map(id => <button type="button" key={id} aria-pressed={!s.hidden.includes(id)} onClick={() => toggleAccount(id)}><Account id={id} /></button>)}</div>
        <span className="grow" />
        <Btn kind="primary" onClick={() => findTime()}><Icon name="search" size={15} />Find a time</Btn>
      </header>
      <Week />
      <aside className="calendar-side">
        {s.find ? <FindTime where="desktop" /> : <EventDetail event={event} where="desktop" />}
        {!s.find && <p className="shared-note"><Icon name="lock" size={14} />People at work see Personal events as busy, without the title.</p>}
      </aside>
    </div>
  )
}
