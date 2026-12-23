import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Icon } from '@app/Icon'
import { AgentFeed, CalendarProfile } from '@app/CalendarAgent'
import { calendarProfiles } from './fixtures/agenda'
import { conflicts, fromLocalFields, localFields } from '@shared/geni-logic'
import { checkEvent } from '../../src/main/geni/validation'
import { calendarLabel, calendarSelection, clock, dayLabel, dayOf, names, newDraft, offset, providers, range, rowsFor, suggestion } from './fixtures/agenda'
import { stageOf } from './fixtures/meetings.mjs'
import { dispatch } from './fixtures/geni'
import './calendar.css'

const phone=window.frameElement.id==='phone'
export const plan=async change=>(await dispatch({op:'change',request:{change}})).data

export function CalendarActions({result,work,show}) {
  if (!result) return null
  return <>
    {!!result.items?.length && <div className="chat-agenda">
      {result.items.map(item=>{
        const row=work.calendar.events.find(e=>e.id===item.id)
        return <button type="button" key={item.id} className="chat-event" onClick={()=>show(item.id)} disabled={!row}>
          <time>{item.time}</time>
          <span><strong>{item.title}</strong><small><i className="cal-dot" data-provider={item.calendar}/>
            {row && !row.cancelled?names[item.calendar]:'Off calendar'}</small></span>
          <Icon name="arrowRight" size={14}/>
        </button>
      })}
    </div>}
    {result.openLabel && <div className="g-actions"><button type="button" className="small"
      onClick={()=>show(result.proposal || calendarSelection('agenda'))}>{result.openLabel}</button></div>}
  </>
}

export function Tool({icon,label,...props}) {
  return <button type="button" className="cal-tool" title={label} aria-label={label} {...props}><Icon name={icon} size={16}/></button>
}

export function Sheet({title,close,children,className='',subtitle,action}) {
  const modal=useRef()
  useLayoutEffect(()=>{
    const node=modal.current
    node.showModal()
    return ()=>node.close()
  },[])
  return createPortal(<dialog className={'cal-sheet '+className} aria-label={title} ref={modal}
    onCancel={e=>{e.preventDefault();close()}} onKeyDown={e=>e.stopPropagation()}>
    <div className="cal-title"><h2>{title}</h2>{subtitle}{action}<Tool icon="close" label="Close dialog" onClick={close}/></div>
    {children}
  </dialog>,document.body)
}

export function Week({calendar,day,setDay,events}) {
  const today=dayOf(calendar.now,calendar.zone)
  const weekday=new Date(day+'T12:00Z').getUTCDay()
  const monday=offset(day,-((weekday+6)%7))
  const month=new Date(day+'T12:00Z').toLocaleDateString('en-US',{month:'long',year:'numeric',timeZone:'UTC'})
  const jump=useRef()
  return <div className="cal-strip">
    <div className="cal-month">
      <button type="button" className="cal-date" aria-label="Go to date" onClick={()=>jump.current.showPicker?.()}>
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
        const count=events.filter(e=>e.start && dayOf(e.start,calendar.zone)===date).length
        return <button type="button" key={date} aria-pressed={date===day} aria-current={date===today?'date':undefined}
          aria-label={title} title={title} data-day={date} data-busy={!!count} onClick={()=>setDay(date)}>
          <small>{letter}</small><span>{Number(date.slice(-2))}</span>
        </button>
      })}
    </div>
  </div>
}

export function Calendars({calendar,hidden,toggle,close}) {
  const [confirm,setConfirm]=useState('')
  const [status,setStatus]=useState('')
  const [problem,setProblem]=useState('')
  const [busy,setBusy]=useState(false)
  const profiles=calendarProfiles(window.parent.preview.get())
  const choices=profiles.filter(p=>!calendar.calendars.some(c=>c.agent?.worker===p.id))
  async function change(id,action,agentChange) {
    setBusy(true)
    setProblem('')
    try {
      const result=await plan(agentChange || (action==='sync'?{op:'sync',calendar:id}:{op:'calendar',calendar:id,action}))
      setStatus(result.message)
      setConfirm('')
      if (action==='connect' && hidden.includes(id)) toggle(id)
    } catch(error) {setProblem(error.message)}
    finally {setBusy(false)}
  }
  const unlinked=calendar.calendars.filter(c=>!c.agent && !c.connected)
  return <Sheet title="Calendars" close={close}>
    {phone ? <p>Add an agent calendar in Meetings on Work laptop. You can refresh it here.</p> :
      !!choices.length && <CalendarProfile additional={calendar.calendars.some(c=>c.agent)} profiles={choices} busy={busy}
        connect={profile=>change('agent-'+profile.scope,'connect',{op:'calendar-agent',action:'connect',worker:profile.id,scope:profile.scope})}/>}
    {[...calendar.calendars.filter(c=>c.connected || c.agent),{id:'local',connected:true}].map(({id,connected,account,syncedAt,agent})=>
      <section className="cal-provider" key={id}>
        {(!agent || phone) && <div className="cal-binding">
          <label><input type="checkbox" disabled={!connected} checked={connected && !hidden.includes(id)}
            onChange={()=>toggle(id)} aria-label={'Show '+names[id]+' calendar'}/>
            <i className="cal-dot" data-provider={id}/>{agent?'Show on agenda':calendarLabel(id)}</label>
          {!agent && connected && syncedAt && <small>{syncedAt===calendar.now?'Just synced':'Synced '+clock(syncedAt,calendar.zone)}</small>}
        </div>}
        {agent ? phone ? <>
          <small>{account} · Read only · {agent.automatic?'Every 30 minutes':'Manual checks'}</small>
          <button type="button" className="small" disabled={busy} onClick={()=>change(id,'sync')}>Check now</button>
        </> : <AgentFeed visible={!hidden.includes(id)} toggle={()=>toggle(id)} profile={profiles.find(p=>p.id===agent.worker)} label={account} busy={busy}
          synced={clock(syncedAt,calendar.zone)} {...agent}
          change={action=>change(id,action,action==='sync'?undefined:{op:'calendar-agent',calendar:id,action})}/> :
        id==='local'?<small>Local meetings have no invitations.</small>:<>
          {connected && <small>{account}</small>}
          {confirm===id?<div>
            <p>Disconnect {providers[id]}? Your private preparation stays in Togle.</p>
            <div className="cal-actions">
              <button type="button" className="small" onClick={()=>setConfirm('')}>Back</button>
              <button type="button" className="small primary" disabled={busy} onClick={()=>change(id,'disconnect')}>
                Confirm disconnect
              </button>
            </div>
          </div>:<div className="cal-actions">
            {connected && <button type="button" className="small" aria-label={'Sync '+names[id]+' calendar'} disabled={busy}
              onClick={()=>change(id,'sync')}><Icon name="refresh" size={13}/>Sync now</button>}
            {!phone?<button type="button" className="link" disabled={busy} aria-label={'Disconnect '+names[id]+' calendar'}
              onClick={()=>{setStatus('');setConfirm(id)}}>Disconnect</button>:
              <small>Manage connections on Work laptop.</small>}
          </div>}
        </>}
      </section>)}
    {!phone && !!unlinked.length && <details className="cal-more-profiles cal-direct">
      <summary>Connect {unlinked.map(c=>providers[c.id]).join(' or ')} directly</summary>
      <small>Use a direct connection to send invitations and edit meetings.</small>
      {unlinked.map(({id})=><section className="cal-provider" key={id}>
        <b>{providers[id]}</b>
        {confirm===id?<div>
          <p>Connect the sample {names[id]} calendar on Work laptop? No sign-in is required in the preview.</p>
          <div className="cal-actions">
            <button type="button" className="small" onClick={()=>setConfirm('')}>Back</button>
            <button type="button" className="small primary" disabled={busy} onClick={()=>change(id,'connect')}>Connect sample calendar</button>
          </div>
        </div>:<div className="cal-actions"><button type="button" className="small" disabled={busy}
          aria-label={'Connect '+names[id]+' calendar'} onClick={()=>{setStatus('');setConfirm(id)}}>Set up connection</button></div>}
      </section>)}
    </details>}
    {problem?<p role="alert">{problem}</p>:status && <p role="status">{status}</p>}
    <footer><button type="button" className="primary" onClick={close}>Done</button></footer>
  </Sheet>
}

export function EventEditor({work,initial,day,close,save}) {
  const {calendar}=work
  const {zone,now}=calendar
  const row=initial.event
  const [original]=useState(()=>initial.draft || row || newDraft(calendar,day))
  const [draft,update]=useState(()=>({...original,...localFields(original.start,zone),guests:original.guests.join(', ')}))
  const guestLists=useRef({})
  const [step,setStep]=useState(initial.mode==='cancel'?'cancel':'edit')
  const [busy,setBusy]=useState(false)
  const [problem,setProblem]=useState('')
  const cancelling=step==='cancel',reviewing=step==='review'
  const external=draft.calendar!=='local'
  const title=cancelling?'Cancel meeting?':reviewing?(row?'Review changes':'Review invitation'):row?'Edit meeting':'New meeting'
  const current=calendar.events.find(e=>e.id===row?.id)
  const stale=row && (current?.version!==row.version || stageOf(row.id,work)!=='upcoming')
  const provider=calendar.calendars.find(e=>e.id===draft.calendar)
  const start=fromLocalFields(draft.day,draft.time,zone)
  const details={calendar:draft.calendar,title:draft.title.trim(),minutes:Number(draft.minutes),start,
    guests:external?draft.guests.split(/[,;\s]+/).filter(Boolean):[]}
  const recipients=[...new Set([...(row?.guests || []),...(cancelling?[]:details.guests)])]
  const notify=recipients.length>0
  const rows=rowsFor(work)
  const clashes=conflicts(details,rows,row?.id)
  const free=clashes.length && suggestion(details,rows,row?.id,calendar)
  const fields=(key)=>({value:draft[key],onChange:e=>{
    const value=e.target.value
    if (key==='calendar') {
      guestLists.current[draft.calendar]=draft.guests
      update({...draft,calendar:value,guests:guestLists.current[value] || ''})
    } else update({...draft,[key]:value})
    setProblem('')
  }})
  async function submit(e) {
    e.preventDefault()
    if (busy || stale) return
    setProblem('')
    try {
      if (!cancelling) {
        checkEvent(details)
        if (start<now) throw Error('Choose a future time.')
        if (external && !provider?.connected) throw Error('Connect this calendar on Work laptop first.')
        if (step==='edit' && (notify || clashes.length)) return setStep('review')
      }
      setBusy(true)
      const command={op:cancelling?'cancel-event':'save-event',id:row?.id,version:row?.version,
        ...(!cancelling?{draft:details}:{}),...(notify?{notifyGuests:true}:{})}
      const result=await plan(command)
      save(cancelling?undefined:result.id,result.message)
    } catch(error) {setProblem(error.message)}
    finally {setBusy(false)}
  }
  return <Sheet title={title} close={close}>
    <form onSubmit={submit} noValidate className="cal-editor">
      {cancelling || reviewing?<div className="cal-review">
        <h3>{cancelling?row.title:details.title}</h3>
        <p>{calendarLabel(draft.calendar)} · {dayLabel(cancelling?row.start:start,calendar)} · {range(cancelling?row:details,calendar)}</p>
        {reviewing && row && row.start!==start && <small>Previously {dayLabel(row.start,calendar)} · {range(row,calendar)}</small>}
        {notify && <p>{cancelling?'The cancellation would notify ':row?'The change would notify ':'The invitation would go to '}{recipients.join(', ')}.</p>}
        {cancelling?<small>Your private preparation stays in Togle.</small>:
          <small>The invitation excludes Geni chat, notes and agent context.</small>}
        <small className="cal-preview-note">Preview only · No calendar changes or emails leave this device.</small>
      </div>:<>
        <label>Title<input type="text" maxLength={160} placeholder="Meeting title" autoFocus {...fields('title')}/></label>
        <label>Calendar<select disabled={row && row.calendar!=='local'} {...fields('calendar')}>
          {calendar.calendars.filter(info=>!info.agent && (info.connected || info.id===draft.calendar)).map(info=>
            <option value={info.id} key={info.id}>{calendarLabel(info.id)} · {info.account}</option>)}
          <option value="local">Togle · No invitations</option>
        </select></label>
        <div className="cal-time">
          <label>Date<input type="date" min={dayOf(now,zone)} {...fields('day')}/></label>
          <label>Start<input type="time" {...fields('time')}/></label>
          <label>Minutes<input type="number" min={5} max={1440} {...fields('minutes')}/></label>
        </div>
        <small>Work laptop · {zone.replaceAll('_',' ')}</small>
        {external?<label>Guests<input type="text" placeholder="Email addresses, separated by commas" {...fields('guests')}/></label>:
          <small>Only you can see this event in Togle.</small>}
        {external && !draft.guests && Object.values(guestLists.current).some(Boolean) &&
          <small role="status">Your guest list stays with the calendar where you entered it.</small>}
      </>}
      {!cancelling && !!clashes.length && <div className="cal-conflict" role="status">
        <Icon name="clock" size={16}/><div>Overlaps {clashes.map(e=>e.calendar===draft.calendar?e.title:'a busy time on another calendar').join(', ')}.
          {!!free && !reviewing && <button type="button" className="link" onClick={()=>update({...draft,...localFields(free,zone)})}>
            Use {clock(free,zone)}</button>}</div>
      </div>}
      {stale?<p role="alert">This meeting changed on another device. Close and reopen it to review the latest details.</p>:
        problem && <p role="alert">{problem}</p>}
      <footer>
        {row && step==='edit' && <button type="button" className="cal-danger link" onClick={()=>{setProblem('');setStep('cancel')}}>Cancel meeting</button>}
        <button type="button" onClick={()=>{setProblem('');step==='edit'?close():setStep('edit')}}>
          {cancelling?'Keep meeting':reviewing?'Edit details':row?'Discard':'Cancel'}</button>
        <button type="submit" disabled={busy || stale || row?.readOnly}
          className={cancelling?'primary cal-danger':'primary'}>{busy?'Saving…':cancelling?'Confirm cancellation':
            reviewing?(row?'Confirm changes':'Confirm meeting'):(notify || clashes.length)?(row?'Review changes':'Review meeting'):row?'Save changes':'Create meeting'}</button>
      </footer>
    </form>
  </Sheet>
}
