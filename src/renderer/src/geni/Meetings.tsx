import { assistantName } from '@shared/geni-presence'
import { useState } from 'react'
import { runsInTerminal } from '@shared/runner'
import { AgentFeed, CalendarProfile } from '../CalendarAgent'
import { GENI_LOCAL, isAgentCalendar, calendarName, geniDate, type GeniCalendarInfo, type GeniEvent, type GeniEventDraft } from '@shared/geni'
import { conflicts, meetingTime, suggestedCall, upcoming } from '@shared/geni-logic'
import { meetingDraft } from '@shared/geni-client'
import { AgentMark } from '../AgentMark'
import { Icon } from '../Icon'
import { Heading, Links, Row, Section, SessionPicker, ToolButton } from './Common'
import { useGeni } from './desktop'
import { DateTime } from './Work'

export function CalendarAgentSetup() {
  const { client, state, view } = useGeni()
  if (!view) return null
  const linked = new Set(view.calendars.flatMap(c => c.agent ? [c.agent.worker] : []))
  const inbox = new Set(view.team?.filter(m => m.role === 'email').map(m => m.worker))
  const profiles = view.workers.filter(w => !linked.has(w.id) && w.scope && w.online && !w.accountChanged &&
    w.login?.state !== 'signed-out' && !runsInTerminal(w.runner) && (w.start || w.device === GENI_LOCAL && !w.folder))
    .sort((a,b) => Number(inbox.has(b.id)) - Number(inbox.has(a.id)))
  if (!profiles.length && linked.size) return null
  return <CalendarProfile additional={!!linked.size} profiles={profiles} busy={state.busy} connect={worker =>
    void client.change({op:'calendar-agent', action:'connect', worker:worker.id, scope:worker.scope!})}/>
}

export function Calendar({ info }: { info: GeniCalendarInfo }) {
  const { client, state, view } = useGeni()
  const [show, setShow] = useState(false)
  const [busy, setBusy] = useState(false)
  const [clientId, setClient] = useState('')
  const [secret, setSecret] = useState('')
  const calendar = info.id
  if (isAgentCalendar(calendar)) {
    if (!info.agent) return null
    const agent = info.agent
    return <AgentFeed profile={view?.workers.find(w => w.id === agent.worker)} label={info.account || 'Agent calendar'}
      visible={!info.hidden} toggle={info.connected ? () => void client.change({op:'calendar-visibility',calendar,hidden:!info.hidden},undefined,true) : undefined}
      busy={state.busy} error={info.error} synced={info.syncedAt ? geniDate(info.syncedAt,view!.zone) : undefined}
      checking={agent.checking} automatic={agent.automatic} canSchedule={agent.canSchedule}
      change={action => void client.change(action === 'sync' ? {op:'sync', calendar} : {op:'calendar-agent', calendar, action})}/>
  }
  const connect = async () => {
    setBusy(true)
    const result = await client.change({ op: 'calendar', calendar, action: 'connect',
      clientId: clientId.trim() || undefined, clientSecret: secret.trim() || undefined })
    setBusy(false)
    setSecret('')
    if (result) setShow(false)
  }
  return <section className="g-confirm">
    <div className="g-line"><b>{calendarName(calendar)}</b>{info.connected && <span className="g-chip" data-tone="ok">Connected</span>}</div>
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
    <CalendarAgentSetup/>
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
  const connected = v.calendars.filter(c => c.connected && !c.agent)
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
      <small>Usual length · {minutes} minutes{external && calendar === v.memory.defaultMeeting.calendar && ' · ' + calendarName(calendar)}</small>}
    {review ? <section className="g-confirm">
      <b>{draft.title}</b>
      <small>{geniDate(start!, v.zone)} · {draft.minutes} min</small>
      <p>{calendarName(calendar)} will notify affected guests.</p>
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
          {v.calendars.filter(c => !c.agent && (c.connected || c.id === calendar)).map(c =>
            <option key={c.id} value={c.id}>{calendarName(c.id)}</option>)}
        </select></label>
        {external && <label>Guests<textarea rows={2} placeholder="Email addresses, separated by commas" value={guests} onChange={e => setGuests(e.target.value)} /></label>}
        <button className="link" onClick={() => client.push({ page: 'calendars' })}>{connected.length ? 'Manage calendars' : 'Connect Google or Outlook'}</button>
        {Number.isFinite(start) && start + draft.minutes * 60_000 <= v.now && <small>Choose a future time.</small>}
      </> : <p className="g-sub">Next, choose the agent sessions {assistantName(view)} should use. Set a date and invite guests whenever you’re ready.</p>}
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
    <p className="g-sub">Choose what {assistantName(view)} can read to prepare for “{event.title}”. Checking progress won’t interrupt agents.</p>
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
    {scheduled ? <small>{geniDate(event.start!, v.zone)} · {event.minutes} min · {calendarName(event.calendar)}</small> :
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
    {event.readOnly && <small>To change this event, open {calendarName(event.calendar)}.</small>}
    {cancel && <div className="g-confirm">
      <b>Cancel “{cancel.title}”?</b>
      {!!cancel.guests.length && <p>{calendarName(cancel.calendar)} will notify {cancel.guests.join(', ')}.</p>}
      <p>Your preparation stays in Togle.</p>
      <div className="g-actions">
        <button onClick={() => setCancel(undefined)}>Keep meeting</button>
        <button className="g-danger" onClick={() => void cancelMeeting()} disabled={state.busy}>{cancel.guests.length ? 'Cancel & notify' : 'Confirm cancellation'}</button>
      </div>
    </div>}
    <div className="g-box">
      <Row icon="agents" title={'Agents & sessions' + (event.sources.length ? ' · ' + event.sources.length : '')}
        note={!event.sources.length && (v.memory?.meetings[event.id]?.sources ? 'Review your usual sessions' : 'Add the work ' + assistantName(view) + ' should read')} onClick={() => client.push({ page: 'sources', id: event.id })} />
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

function UpcomingMeeting({ event }: { event: GeniEvent }) {
  const { client, view, nav } = useGeni()
  const { day, month, label } = meetingTime(event.start!, event.minutes, view!.now, view!.zone)
  const linked = view!.sessions.filter(s => event.sources.includes(s.id))
  const count = event.sources.length
  return <article className="g-upcoming">
    <div className="g-line">
      <time dateTime={new Date(event.start!).toISOString()}><small>{month}</small>{day}</time>
      <div className="g-grow"><b>{event.title}</b><small>{label}</small></div>
    </div>
    {count > 0 && <div className="g-actions">
      {linked.slice(0, 3).map(s => <AgentMark key={s.id} name={s.agent} runner={s.runner} quiet />)}
      <small>{count} linked session{count !== 1 && 's'}</small>
    </div>}
    <div className="g-actions">
      <button className="primary g-grow" onClick={() => client.meeting(event.id)}>{event.prepared ? 'Open preparation' : 'Prepare meeting'}</button>
      <button onClick={() => nav.start(event.id)}>Start</button>
    </div>
  </article>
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
      row.endedAt ? 'Ended' : row.prepared ? 'Prepared' : row.start ? calendarName(row.calendar) : 'Open preparation'].filter(Boolean).join(' · ')}
    onClick={() => row.endedAt && row.call ? client.followUp(row.call, row.id) : client.meeting(row.id)} />
  return <>
    <Heading action={<button className="link" onClick={() => client.push({ page: 'calendars' })}>
      <Icon name="calendar" />{v.calendars.some(c => c.connected) ? 'Calendars' : 'Connect calendar'}</button>}>Meetings</Heading>
    <div className="g-actions g-meeting-actions">
      <button onClick={() => void client.run('/schedule')}><Icon name="plus" />Schedule meeting</button>
      <button onClick={() => nav.start()}><Icon name="mic" />Start now</button>
    </div>
    <Section title="Upcoming">
      {!next.length && <p className="g-sub">No upcoming meetings. Prepare now or connect your calendar.</p>}
      {next.slice(0, all ? undefined : 3).map(row => <UpcomingMeeting key={row.id} event={row} />)}
      {next.length > 3 && <button className="link" onClick={() => setAll(!all)}>{all ? 'Show less' : 'All upcoming · ' + next.length}</button>}
    </Section>
    <button className="link" onClick={() => void client.run('/prepare')}><Icon name="ask" />Prepare without a date</button>
    {!!preps.length && <Section title="Preparation">{preps.map(item)}</Section>}
    {!!older.length && <details className="g-detail"><summary>Past meetings · {older.length}</summary>{older.map(item)}</details>}
    <div className="g-box">
      <Row icon="history" title="Meeting notes" onClick={() => { setOpen(false); nav.meetingList() }} />
      <Row icon="record" title="Recordings" onClick={() => client.push({ page: 'recordings' })} />
    </div>
  </>
}
