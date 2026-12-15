import { useState } from 'react'
import { GENI_CALENDARS, geniDate, type GeniCalendarInfo, type GeniEvent, type GeniEventDraft } from '@shared/geni'
import { conflicts, suggestedCall, upcoming } from '@shared/geni-logic'
import { meetingDraft } from '@shared/geni-client'
import { Icon } from '../Icon'
import { Heading, Links, Row, Section, SessionPicker, ToolButton } from './Common'
import { useGeni } from './desktop'
import { DateTime } from './Work'

function Calendar({ info }: { info: GeniCalendarInfo }) {
  const { client, state, view } = useGeni()
  const [show, setShow] = useState(false)
  const [busy, setBusy] = useState(false)
  const [clientId, setClient] = useState('')
  const [secret, setSecret] = useState('')
  const calendar = info.id
  const connect = async () => {
    setBusy(true)
    const result = await client.change({ op: 'calendar', calendar, action: 'connect',
      clientId: clientId.trim() || undefined, clientSecret: secret.trim() || undefined })
    setBusy(false)
    setSecret('')
    if (result) setShow(false)
  }
  return <section className="g-confirm">
    <div className="g-line"><b>{GENI_CALENDARS[calendar]}</b>{info.connected && <span className="g-chip" data-tone="ok">Connected</span>}</div>
    {info.account && <small>{info.account}</small>}
    {info.error && <p role="alert">{info.error}</p>}
    {info.connected ? <>
      <small>{info.syncedAt ? 'Last sync · ' + geniDate(info.syncedAt, view!.zone) : 'Ready to sync'}</small>
      {show && <p>Disconnect this calendar? Events stay in your calendar and private prep stays in Togle.</p>}
      <div className="g-actions">
        {!show && <button disabled={state.busy} onClick={() => void client.change({ op: 'sync', calendar })}>
          <Icon name="refresh" />Sync now</button>}
        {show && <button disabled={state.busy} onClick={() => {
          setShow(false)
          void client.change({ op: 'calendar', calendar, action: 'disconnect' })
        }}>Confirm disconnect</button>}
        <button className="link" disabled={state.busy} onClick={() => setShow(!show)}>{show ? 'Keep' : 'Disconnect'}</button>
      </div>
    </> : busy ? <>
      <p>Finish sign-in in your browser.</p>
      <button onClick={() => void client.change({ op: 'calendar', calendar, action: 'cancel' })}>Cancel sign-in</button>
    </> : <>
      {show && !info.configured && <>
        <p>Use your organization’s {calendar === 'google' ? 'Google desktop OAuth client' : 'Microsoft desktop app with the http://localhost redirect'}.</p>
        <label>Client ID<input value={clientId} onChange={e => setClient(e.target.value)} autoComplete="off" maxLength={500} /></label>
        {calendar === 'google' && <label>Desktop client secret (if required)<input type="password" value={secret} autoComplete="off"
          onChange={e => setSecret(e.target.value)} maxLength={500} /></label>}
      </>}
      <button disabled={state.busy || show && !info.configured && !clientId.trim()}
        onClick={() => info.configured || show ? void connect() : setShow(true)}>
        <Icon name="link" />{info.configured || show ? 'Connect calendar' : 'Set up connection'}</button>
    </>}
  </section>
}

export function Calendars() {
  const { view } = useGeni()
  return <>
    <Heading>Calendars</Heading>
    <p className="g-sub">See upcoming events and schedule meetings on {view!.host}. You review guest invitations before sending. Agents and private prep stay out of invites.</p>
    {view!.calendars.map(info => <Calendar key={info.id} info={info} />)}
    <p className="g-sub">Choose Togle when scheduling to keep a meeting local.</p>
  </>
}

export function EventForm({ initial, event }: { initial: GeniEventDraft; event?: GeniEvent }) {
  const { state, view, client } = useGeni()
  const v = view!
  const [original] = useState(event)
  const [title, setTitle] = useState(initial.title)
  const [start, setStart] = useState(initial.start)
  const [minutes, setMinutes] = useState(String(initial.minutes))
  const [calendar, setCalendar] = useState(initial.calendar)
  const [guests, setGuests] = useState(initial.guests.join(', '))
  const [review, setReview] = useState(false)
  const dated = start !== undefined
  const external = calendar !== 'local'
  const connected = v.calendars.filter(c => c.connected)
  const draft: GeniEventDraft = { title: title.trim(), start, minutes: Number(minutes), calendar,
    guests: external ? guests.split(/[,\s;]+/).filter(Boolean) : [] }
  const collisions = conflicts(draft, v.events, original?.id)
  const valid = !!draft.title && (!dated || Number.isFinite(start) && start + draft.minutes * 60_000 > v.now) &&
    Number.isInteger(draft.minutes) && draft.minutes >= 5 && draft.minutes <= 1440 && (!external || connected.some(c => c.id === calendar))
  const notify = external && !!(original?.guests.length || draft.guests.length)
  const submit = async () => {
    if (notify && !review) { setReview(true); return }
    const result = await client.change({ op: 'save-event', id: original?.id, version: original?.version,
      draft, notifyGuests: notify && review ? true : undefined })
    if (result?.id) {
      client.meeting(result.id)
      if (!original && !dated) client.push({ page: 'sources', id: result.id })
    }
  }
  const label = !dated ? 'Prepare meeting' : original?.start ? 'Edit meeting' : 'Schedule meeting'
  return <>
    <Heading>{review ? 'Review invitations' : label}</Heading>
    {!original && !review && dated && v.memory?.defaultMeeting && Number(minutes) === v.memory.defaultMeeting.minutes &&
      <small>Usual length · {minutes} minutes{external && calendar === v.memory.defaultMeeting.calendar && ' · ' + GENI_CALENDARS[calendar]}</small>}
    {review ? <section className="g-confirm">
      <b>{draft.title}</b>
      <small>{geniDate(start!, v.zone)} · {draft.minutes} min</small>
      <p>{GENI_CALENDARS[calendar]} will notify affected guests.</p>
      {!!draft.guests.length && <p>Invited · {draft.guests.join(', ')}</p>}
      {original?.guests.some(address => !draft.guests.includes(address)) &&
        <p>Removed · {original.guests.filter(address => !draft.guests.includes(address)).join(', ')}</p>}
      <button onClick={() => setReview(false)}>Edit details</button>
    </section> : <>
      <label>Meeting title<input value={title} onChange={e => setTitle(e.target.value)} maxLength={160} placeholder="What are you discussing?" /></label>
      {dated ? <>
        <DateTime at={start} onChange={setStart} />
        <label>Duration in minutes<input type="number" min={5} max={1440} value={minutes} onChange={e => setMinutes(e.target.value)} /></label>
        <label>Calendar<select value={calendar} onChange={e => setCalendar(e.target.value as GeniEventDraft['calendar'])}
          disabled={!!original && original.calendar !== 'local'}>
          <option value="local">Togle · No invites</option>
          {v.calendars.filter(c => c.connected || c.id === calendar).map(c =>
            <option key={c.id} value={c.id}>{GENI_CALENDARS[c.id]}</option>)}
        </select></label>
        {external && <label>Guests<textarea rows={2} placeholder="Email addresses, separated by commas" value={guests} onChange={e => setGuests(e.target.value)} /></label>}
        <button className="link" onClick={() => client.push({ page: 'calendars' })}>{connected.length ? 'Manage calendars' : 'Connect Google or Outlook'}</button>
        {Number.isFinite(start) && start + draft.minutes * 60_000 <= v.now && <small>Choose a future time.</small>}
      </> : <p className="g-sub">Next, choose the agent sessions Geni should use. Set a date and invite guests whenever you’re ready.</p>}
    </>}
    {!!collisions.length && <p className="g-note">Overlaps with {collisions.map(e => e.title).join(', ')}.</p>}
    <button className="primary" disabled={state.busy || !valid} onClick={() => void submit()}>
      {state.busy ? 'Saving…' : review ? original?.start ? 'Save & notify guests' : 'Send invitations' : notify ? 'Review invitations' :
        !original && !dated ? 'Choose sessions' : original?.start || !dated ? 'Save changes' : 'Schedule meeting'}</button>
  </>
}

export function Sources({ event }: { event: GeniEvent }) {
  const { view, client, state } = useGeni()
  const [initial] = useState(event)
  const usual = !initial.sources.length && view!.memory?.meetings[event.id]?.sources
  const [ids, setIds] = useState(usual || initial.sources)
  const missing = ids.filter(id => !view!.sessions.some(s => s.id === id))
  const save = async () => {
    if (await client.change({ op: 'sources', id: initial.id, version: initial.version, ids })) client.meeting(event.id)
  }
  return <>
    <Heading>Agents & sessions</Heading>
    <p className="g-sub">Choose what Geni can read to prepare for “{event.title}”. Checking progress won’t interrupt agents.</p>
    {usual && <div className="g-note">You chose these sessions for the last two meetings in this series.
      <button className="link" onClick={() => setIds([])}>Clear selection</button></div>}
    <SessionPicker view={view!} value={ids} onChange={setIds} byAgent />
    {missing.length > 0 && <button onClick={() => setIds(ids.filter(id => !missing.includes(id)))}>Remove unavailable sessions ({missing.length})</button>}
    <div className="g-sticky">
      <button className="primary" disabled={state.busy || !!missing.length} onClick={() => void save()}>
        {ids.length ? 'Use ' + ids.length + (ids.length === 1 ? ' session' : ' sessions') : 'Continue without sessions'}</button>
    </div>
  </>
}

function Preparation({ event }: { event: GeniEvent }) {
  const { view, client, state, nav, setOpen } = useGeni()
  const v = view!
  const [cancel, setCancel] = useState<GeniEvent>()
  const scheduled = !!event.start
  const when = scheduled ? event.start! - 900_000 : undefined
  const check = suggestedCall('release', v, event.sources)
  const plan = !!when && when > v.now
  const past = !!event.endedAt || !!event.past || scheduled && event.start! + event.minutes * 60_000 <= v.now
  const edit = () => client.push({ page: 'event', id: event.id, draft: {
    title: event.title, minutes: event.minutes, guests: event.guests, calendar: event.calendar,
    start: event.start || meetingDraft(v.now, true).start
  } })
  const cancelMeeting = async () => {
    if (!cancel) return
    const result = await client.change({ op: 'cancel-event', id: cancel.id, version: cancel.version,
      notifyGuests: cancel.guests.length ? true : undefined })
    if (result) client.meeting()
  }
  return <>
    <button className="g-back link" onClick={() => client.meeting()}><Icon name="back" />All meetings</button>
    <Heading action={!event.readOnly && !event.endedAt && <ToolButton icon={scheduled ? 'pencil' : 'calendar'}
      title={scheduled ? 'Edit meeting' : 'Schedule this meeting'} onClick={edit} />}>{event.title}</Heading>
    {scheduled ? <small>{geniDate(event.start!, v.zone)} · {event.minutes} min · {GENI_CALENDARS[event.calendar]}</small> :
      <small>{event.cancelled ? 'Unscheduled · Prep saved' : 'Private preparation'}</small>}
    {!!event.guests.length && <details className="g-detail"><summary>Guests · {event.guests.length}</summary><p>{event.guests.join(', ')}</p></details>}
    <div className="g-actions">
      {past && event.call ? <>
        <button className="primary" onClick={() => client.followUp(event.call!, event.id)}>Follow up</button>
        <button onClick={() => { setOpen(false); nav.openCall(event.call!) }}>View notes</button>
      </> : !event.endedAt && <button className="primary" onClick={() => nav.start(event.id)}><Icon name="mic" />Start meeting</button>}
      {!scheduled && !event.endedAt && <button onClick={edit}>Schedule</button>}
      {scheduled && !event.readOnly && !past && <button className="link" onClick={() => setCancel(event)}>Cancel meeting</button>}
    </div>
    {event.readOnly && <small>To change this event, open {GENI_CALENDARS[event.calendar]}.</small>}
    {cancel && <div className="g-confirm">
      <b>Cancel “{cancel.title}”?</b>
      {!!cancel.guests.length && <p>{GENI_CALENDARS[cancel.calendar]} will notify {cancel.guests.join(', ')}.</p>}
      <p>Your preparation stays in Togle.</p>
      <div className="g-actions">
        <button onClick={() => setCancel(undefined)}>Keep meeting</button>
        <button className="g-danger" onClick={() => void cancelMeeting()} disabled={state.busy}>{cancel.guests.length ? 'Cancel & notify' : 'Confirm cancellation'}</button>
      </div>
    </div>}
    <div className="g-box">
      <Row icon="agents" title={'Agents & sessions' + (event.sources.length ? ' · ' + event.sources.length : '')}
        note={!event.sources.length && (v.memory?.meetings[event.id]?.sources ? 'Review your usual sessions' : 'Add the work Geni should read')} onClick={() => client.push({ page: 'sources', id: event.id })} />
      {!!event.sources.length && <Links ids={event.sources} />}
    </div>
    <div className="g-actions">
      {v.sessions.some(s => event.sources.includes(s.id) && s.online && s.send) &&
        <button onClick={() => client.messageSession(event.sources)}>Message an agent</button>}
      {!past && <button onClick={() => void client.run('/agenda')}>Draft agenda</button>}
      <button onClick={() => void client.run('/risks')}>Find blockers</button>
      {!!event.sources.length && !past && !event.cancelled && <button onClick={() => client.push({ page: 'delegate',
        call: { ...check, event: event.id, ...(plan ? { timing: 'once', when } : {}) } })}>
        {plan ? 'Check 15 min before' : 'Delegate a check'}</button>}
    </div>
  </>
}

export function MeetingHome() {
  const { state, view, client, nav, setOpen } = useGeni()
  const v = view!
  const [all, setAll] = useState(false)
  const event = v.events.find(e => e.id === state.event)
  if (event) return <Preparation event={event} />
  const next = upcoming(v.events, v.now)
  const preps = v.events.filter(e => !e.start && !e.endedAt)
  const older = v.events.filter(e => (!!e.start || e.endedAt) && !next.includes(e) && (e.prepared || e.call))
  const item = (row: GeniEvent) => <Row key={row.id} icon={row.start ? 'calendar' : 'file'} title={row.title}
    note={[row.start ? geniDate(row.start, v.zone) : '', row.sources.length ? row.sources.length + ' linked' : '',
      row.endedAt ? 'Ended' : row.prepared ? 'Prepared' : row.start ? GENI_CALENDARS[row.calendar] : 'Open preparation'].filter(Boolean).join(' · ')}
    onClick={() => row.endedAt && row.call ? client.followUp(row.call, row.id) : client.meeting(row.id)} />
  return <>
    <Heading action={<ToolButton icon="calendar" title="Manage calendars" onClick={() => client.push({ page: 'calendars' })} />}>Meetings</Heading>
    <div className="g-actions">
      <button className="primary" onClick={() => nav.start()}><Icon name="mic" />Start meeting</button>
      <button onClick={() => void client.run('/prepare')}>Prepare</button>
      <button onClick={() => void client.run('/schedule')}>Schedule</button>
    </div>
    <Section title="Upcoming" detail={<button className="link" onClick={() => client.push({ page: 'calendars' })}>Calendars</button>}>
      {!next.length && <p className="g-sub">No upcoming meetings. Start a private prep or connect a calendar to see what’s next.</p>}
      {next.slice(0, all ? undefined : 3).map(item)}
      {next.length > 3 && <button className="link" onClick={() => setAll(!all)}>{all ? 'Show less' : 'All upcoming · ' + next.length}</button>}
    </Section>
    {!!preps.length && <Section title="Preparation">{preps.map(item)}</Section>}
    {!!older.length && <details className="g-detail"><summary>Past meetings · {older.length}</summary>{older.map(item)}</details>}
    <div className="g-box">
      <Row icon="history" title="Meeting notes" onClick={() => { setOpen(false); nav.meetingList() }} />
      <Row icon="record" title="Recordings" onClick={() => client.push({ page: 'recordings' })} />
    </div>
  </>
}
