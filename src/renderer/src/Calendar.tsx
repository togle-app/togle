import { useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type ReactNode, type FormEvent } from 'react'
import { createPortal } from 'react-dom'
import { calendarName, type GeniCalendarInfo, type GeniEvent, type GeniEventDraft, type GeniSnapshot } from '@shared/geni'
import { addresses, calendarLabel, clock, dayLabel, dayOf, eventError, guestReview, happeningOn, offset, range, timeSuggestion, type CalendarId } from '@shared/calendar'
import { conflicts, fromLocalFields, localFields } from '@shared/geni-logic'
import { Icon, type IconName } from './Icon'
import { useGeni } from './geni/desktop'
import { Calendar, CalendarAgentSetup } from './geni/Meetings'
import './calendar.css'

export function Tool({icon,label,...props}:ButtonHTMLAttributes<HTMLButtonElement> & {icon:IconName;label:string}) {
  return <button type="button" className="cal-tool" title={label} aria-label={label} {...props}><Icon name={icon} size={16}/></button>
}

export function Sheet({title,close,children,className='',subtitle,action}:{
  title:string;close:()=>void;children:ReactNode;className?:string;subtitle?:ReactNode;action?:ReactNode
}) {
  const modal=useRef<HTMLDialogElement>(null)
  useLayoutEffect(()=>{
    const node=modal.current!
    node.showModal()
    return ()=>node.close()
  },[])
  return createPortal(<dialog className={'cal-sheet '+className} aria-label={title} ref={modal}
    onCancel={e=>{e.preventDefault();close()}} onKeyDown={e=>e.stopPropagation()}>
    <div className="cal-title"><h2>{title}</h2>{subtitle}{action}<Tool icon="close" label="Close dialog" onClick={close}/></div>
    {children}
  </dialog>,document.body)
}

export function Week({calendar,day,setDay,events}:{calendar:GeniSnapshot;day:string;setDay:(day:string)=>void;events:GeniEvent[]}) {
  const today=dayOf(calendar.now,calendar.zone)
  const weekday=new Date(day+'T12:00Z').getUTCDay()
  const monday=offset(day,-((weekday+6)%7))
  const month=new Date(day+'T12:00Z').toLocaleDateString('en-US',{month:'long',year:'numeric',timeZone:'UTC'})
  const jump=useRef<HTMLInputElement>(null)
  return <div className="cal-strip">
    <div className="cal-month">
      <button type="button" className="cal-date" aria-label="Go to date" onClick={()=>jump.current?.showPicker?.()}>
        {month}<Icon name="chevron" size={13}/>
      </button>
      <input ref={jump} tabIndex={-1} className="cal-jump" type="date" aria-label="Jump to date" value={day}
        onChange={e=>{if(e.target.value)setDay(e.target.value)}}/>
      <button type="button" className="small" onClick={()=>setDay(today)}>Today</button>
      <Tool icon="chevron" label="Previous week" onClick={()=>setDay(offset(day,-7))}/>
      <Tool icon="chevron" label="Next week" onClick={()=>setDay(offset(day,7))}/>
    </div>
    <div className="cal-week" role="group" aria-label="Week">
      {['M','T','W','T','F','S','S'].map((letter,i)=>{
        const date=offset(monday,i)
        const title=new Date(date+'T12:00Z').toLocaleDateString('en-US',{weekday:'long',month:'long',day:'numeric',timeZone:'UTC'})
        const count=events.filter(e=>happeningOn(e,date,calendar.zone)).length
        return <button type="button" key={date} aria-pressed={date===day} aria-current={date===today?'date':undefined}
          aria-label={title} title={title} data-day={date} data-busy={!!count} onClick={()=>setDay(date)}>
          <small>{letter}</small><span>{Number(date.slice(-2))}</span>
        </button>
      })}
    </div>
  </div>
}


function Profiles({info}:{info:GeniCalendarInfo}) {
  const { client, view, state } = useGeni()
  const [profiles,choose] = useState(info.access?.profiles ?? [])
  if (!info.connected) return null
  const verified = view!.workers.filter(w => w.meetingKey)
  if (!info.access && info.agent) return <small>Verify this CLI profile to allow sources for meeting prep.</small>
  if (!info.access) return <small>{info.error ? 'Sync to verify this calendar again.' : 'Reconnect to verify the account before using agent sources.'}</small>
  const selected = profiles.filter(id => verified.some(w => w.meetingKey === id))
  const dirty = selected.length !== info.access.profiles.length || selected.some(id => !info.access!.profiles.includes(id))
  return <details className="cal-access">
    <summary>Agent profiles · {selected.length} allowed</summary>
    <small>Choose which profiles you can use for {info.account || calendarName(info.id)} meetings. You’ll still choose sources in each meeting.</small>
    {!verified.length && <p>Sign in to a verified agent profile in Settings → Agents first.</p>}
    {verified.map(w => <label key={w.id}>
      <input type="checkbox" checked={selected.includes(w.meetingKey!)} onChange={e =>
        choose(e.target.checked ? [...selected,w.meetingKey!] : selected.filter(id => id!==w.meetingKey))}/>
      <span>{w.name} · {w.host}</span>
    </label>)}
    {dirty && <button type="button" className="primary small" disabled={state.busy} onClick={() =>
      void client.change({op:'calendar-access',calendar:info.id,revision:info.access!.revision,profiles:selected})}>Save access</button>}
  </details>
}

export function CalendarSettings({close}:{close:()=>void}) {
  const {client,state,view} = useGeni()
  const providers = view!.calendars.filter(c => !c.agent && !c.connected)
  const linked = view!.calendars.filter(c => c.agent || c.connected)
  return <Sheet title="Calendars" close={close}>
    <CalendarAgentSetup/>
    {([...linked.map(c => c.id), 'local'] as CalendarId[]).map(id => {
      const info = view!.calendars.find(c => c.id === id)
      const hidden = id === 'local' ? view!.localHidden : info?.hidden
      return <section className="cal-provider" key={id}>
        {!info?.agent && <div className="cal-binding">
          <label><input type="checkbox" aria-label={'Show '+calendarName(id)} disabled={state.busy} checked={!hidden}
            onChange={e => void client.change({op:'calendar-visibility',calendar:id,hidden:!e.target.checked},undefined,true)}/>
            <i className="cal-dot" data-provider={id}/>{calendarLabel(id,view)}</label>
        </div>}
        {info ? <><Calendar info={info}/><Profiles key={info.access?.revision} info={info}/></> :
          <small>Local meetings stay in Togle. No invitations are sent.</small>}
      </section>
    })}
    {!!providers.length && <details className="cal-more-profiles">
      <summary>Connect {providers.map(c => calendarName(c.id)).join(' or ')} directly</summary>
      <small>Use a direct connection to send invitations and edit meetings.</small>
      {providers.map(info => <Calendar key={info.id} info={info}/>)}
    </details>}
    {state.error && <p role="alert">{state.error}</p>}
    <footer><small>Hidden calendars still count toward availability.</small><button onClick={close}>Done</button></footer>
  </Sheet>
}

export function EventEditor({initial,event,cancelling,close,save,cancel}:{
  initial:GeniEventDraft;event?:GeniEvent;cancelling?:boolean;close:()=>void;cancel?:()=>void;save:(id?:string)=>void
}) {
  const {state,client,view} = useGeni()
  const {zone,now,calendars,events} = view!
  const [original]=useState(event)
  const [draft,setDraft]=useState(()=>({...initial,...localFields(initial.start ?? now,zone)}))
  const [timed,setTimed]=useState(!!initial.start)
  const [review,setReview]=useState(false)
  const [problem,setProblem]=useState('')
  const [lists,setLists]=useState<Record<string,string>>({[initial.calendar]:initial.guests.join(', ')})
  const external=draft.calendar!=='local'
  const start=timed?fromLocalFields(draft.day,draft.time,zone):undefined
  const guests=external?addresses(lists[draft.calendar] || ''):[]
  const details:GeniEventDraft={calendar:draft.calendar, title:draft.title.trim(), start, minutes:draft.minutes, guests}
  const stale = original && events.find(e=>e.id===original.id)?.version!==original.version
  const clashes=conflicts(details,events,original?.id)
  const free=clashes.length?timeSuggestion(details,view!,original?.id):undefined
  const notify=!!(guests.length || original?.guests.length)
  const recipients=guestReview(original,details,cancelling)
  const busy=state.busy || state.offline
  const title=cancelling?'Cancel meeting':review?'Review meeting':original?'Edit meeting':'New meeting'
  function change(patch:Partial<typeof draft>) {setProblem('');setDraft({...draft,...patch})}
  async function submit(e:FormEvent) {
    e.preventDefault()
    if (busy || stale || original?.readOnly) return
    if (!cancelling) {
      const problem=eventError(details,now)
      if (problem) return setProblem(problem)
      if (external && !calendars.some(c=>c.id===details.calendar && c.connected && !c.agent)) return setProblem('Connect this calendar first.')
      if (!review && (notify || clashes.length)) return setReview(true)
    }
    const notifyGuests=notify?true:undefined
    const result=await client.change(cancelling && original ?
      {op:'cancel-event',id:original.id,version:original.version,notifyGuests} :
      {op:'save-event',id:original?.id,version:original?.version,draft:details,notifyGuests})
    if (result) save(cancelling?undefined:result.id)
  }
  return <Sheet title={title} close={close}>
    <form onSubmit={submit} noValidate className="cal-editor">
      {cancelling || review ? <div className="cal-review">
        <h3>{details.title}</h3>
        <p>{calendarLabel(details.calendar,view)}{start?' · '+dayLabel(start,view!)+' · '+range(details,view!):''}</p>
        {review && original?.start && original.start!==start && <small>Previously {dayLabel(original.start,view!)} · {range(original,view!)}</small>}
        {!!recipients.invite.length && <p>Invite {recipients.invite.join(', ')}</p>}
        {!!recipients.update.length && <p>Notify {recipients.update.join(', ')} of changes.</p>}
        {!!recipients.remove.length && <p>Send cancellation to {recipients.remove.join(', ')}</p>}
        <small>{cancelling?'Your private preparation stays in Togle.':'Only the invitation details go to the calendar. Guest availability hasn’t been checked.'}</small>
      </div> : <>
        <label>Title<input autoFocus value={draft.title} maxLength={160} placeholder="Meeting title" onChange={e=>change({title:e.target.value})}/></label>
        <label>Calendar<select value={draft.calendar} disabled={!!original && original.calendar!=='local'} onChange={e=>{
          const calendar=e.target.value as CalendarId
          if (calendar!=='local') setTimed(true)
          change({calendar})
        }}>
          <option value="local">{calendarLabel('local')}</option>
          {calendars.filter(c=>c.connected && !c.agent).map(c=><option key={c.id} value={c.id}>{calendarLabel(c.id,view)}</option>)}
        </select></label>
        {!timed && <button className="link" type="button" onClick={()=>setTimed(true)}>Choose a time</button>}
        {timed && <><div className="cal-time">
          <label>Date<input type="date" value={draft.day} onChange={e=>change({day:e.target.value})}/></label>
          <label>Start<input type="time" value={draft.time} onChange={e=>change({time:e.target.value})}/></label>
          <label>Minutes<input type="number" min="5" max="1440" step="5" value={draft.minutes || ''} onChange={e=>change({minutes:Number(e.target.value)})}/></label>
        </div><small>{zone}</small></>}
        {external ? <label>Guests<input type="text" placeholder="Email addresses, separated by commas" value={lists[draft.calendar] ?? ''}
          onChange={e=>{setProblem('');setLists({...lists,[draft.calendar]:e.target.value})}}/></label> :
          <small>Togle keeps this meeting local. No invitations are sent.</small>}
        {!lists[draft.calendar] && Object.values(lists).some(Boolean) && <small>Your guest list stays with the calendar where you entered it.</small>}
      </>}
      {!cancelling && !!clashes.length && <div className="cal-conflict" role="status"><Icon name="clock" size={16}/>
        <div>Overlaps {clashes.map(e=>e.calendar===draft.calendar ? e.title : 'a busy time on another calendar').join(', ')}.
          {!!free && !review && <button type="button" className="link" onClick={()=>change(localFields(free,zone))}>Use {clock(free,zone)}</button>}</div>
      </div>}
      {stale?<p role="alert">This meeting changed on another device. Reopen it to review the current details.</p>:
        (problem || state.error) && <p role="alert">{problem || state.error}</p>}
      <footer>
        {original && cancel && !review && !cancelling && <button type="button" className="link cal-danger"
          disabled={busy || stale || original.readOnly} onClick={cancel}>Cancel meeting</button>}
        <button type="button" onClick={review?()=>setReview(false):close}>{review?'Back':cancelling?'Keep meeting':'Cancel'}</button>
        <button type="submit" disabled={busy || stale || original?.readOnly} className={cancelling?'primary cal-danger':'primary'}>
          {busy?'Saving…':cancelling?'Confirm cancellation':review?original?'Confirm changes':'Confirm meeting':
            notify||clashes.length?original?'Review changes':'Review meeting':original?'Save changes':'Create meeting'}</button>
      </footer>
    </form>
  </Sheet>
}
