import {Question} from './private-question.jsx'
import React,{useState} from 'react'
import {ThreadLink} from './conversation-history'
import {ManageArea} from './account-panel'
import {RouteLine} from './agents'
import {canAct,inspect,execute,prepareBrief,briefStatus,shareBrief,calendarVersion,writeReview} from './mcp'
import {selectedSources,SourceLinks} from './sources'
import {accounts,people,visible,relative,niceDate,offsetDate,appointments,conflict,range,time,times,scheduleDefaults,uid} from './model'
import {Week} from './week'
import {savePreference} from './projects'
import {Connect} from './inbox'
import {failedSources} from './source-recovery.js'
import {SourceNotice} from './source-recovery.jsx'
import {RecapActions} from './goals.jsx'
import {MeetingActions,LocalTranscript} from './live.jsx'
import {useDesk,MobileActions,Top,I,Choice,Seg,Btn,Empty,Badge,Avatar,People,Orb,Field,Modal,Toggle} from './ui'

export function Meetings(){
 const {s,v,narrow,navigate,show,device,ask,remain,railWidth,trial}=useDesk()
 const [find,setFind]=useState(false)
 const week=v.calMode==='week'
 const days=Array.from({length:7},(_,i)=>v.day-(((v.day+8)%7+7)%7)+i)
 const list=appointments(s).filter(e=>v.calScope==='all'||e.account===v.calScope)
 const rows=list.filter(e=>week?days.includes(e.day):e.day===v.day)
 const e=rows.find(e=>e.id===v.eventId)||rows.find(e=>e.day===v.day)||rows[0]
 const cal=Object.keys(s.access).filter(id=>s.access[id].cal&&(v.calScope==='all'||v.calScope===id))
 React.useEffect(()=>{if(e?.id!==v.eventId)navigate({eventId:e?.id})},[e?.id,v.eventId])
 React.useEffect(()=>{if(device==='phone'&&v.calScope!=='all'&&!s.bindings[v.calScope]?.cal)navigate({calScope:'all'})},[device,v.calScope,s.bindings[v.calScope]?.cal])
 const changeDay=day=>navigate({day,eventId:null,eventOpen:false,detail:!narrow})
 function add(){
  if(!cal.length)return device==='phone'?show('settings',{tab:'accounts'}):ask('Connect my calendar',{intent:'connect',feature:'cal',account:v.calScope==='all'?null:v.calScope,resume:'schedule'})
  const draft={...scheduleDefaults(),title:'',guests:[],account:cal[0],day:Math.max(0,v.day)}
  draft.at=times(s,draft.day,30,null,[]).find(x=>!x.reason&&x.at>=600)?.at||840
  show('invite',{event:draft,more:true})
 }
 const trouble=failedSources(s,['cal'],v.calScope)
 const wide=!narrow&&remain-railWidth>=745
 const grid=wide&&week&&cal.length>0
 function changeView(calMode,day=v.day){
  if(!trial)savePreference('calendar.'+device,calMode)
  setFind(false)
  navigate({day,calMode,eventOpen:false,detail:!narrow})
 }
 function findTime(){
  if(grid){
   navigate({eventOpen:false})
   setFind(!find||v.eventOpen)
  }else{
   const day=Math.max(0,v.day)
   ask('Find 30 free minutes '+(day===0?'today':'on '+niceDate(day)),{intent:'free',hint:{day,duration:30,guests:[]}})
  }
 }
 const options=[['all','All accounts'],...Object.keys(accounts).filter(id=>device==='desk'||s.bindings[id].cal).map(id=>[id,accounts[id].name])]
 const choose=<Choice label="Calendar account" options={options} value={options.some(([id])=>id===v.calScope)?v.calScope:'all'} set={calScope=>{navigate({calScope,eventOpen:false,eventId:null,detail:!narrow});setFind(false)}}/>
 return <section className="calendar-page grow">
 {(!narrow||!v.detail)&&<header className="calendar-header">
 <div className="row"><h1>Calendar</h1>{!narrow&&choose}<span className="grow"/>
 <ManageArea page="meetings"/>
 {!narrow&&cal.length>0&&<Btn kind={grid&&find&&!v.eventOpen?'soft':'outline'} onClick={findTime}><I n="calendar2" s={16}/>Find a time</Btn>}
 {options.length>1&&<Btn icon="clock" label="Check status" onClick={()=>show('checkStatus',{kind:'calendar',account:v.calScope})}/>}
 <Btn icon="sliders" label="Calendar connections" onClick={()=>show('settings',{tab:'accounts'})}/>
 <Btn icon="plus" label="New meeting" kind="primary" onClick={add}/><MobileActions/></div>
 <div className="row">{narrow&&choose}<Seg label="Calendar view" value={v.calMode} options={[['agenda','Agenda'],['week','Week']]} set={mode=>changeView(mode)}/></div>
 </header>}
 {grid?<Week {...{days,changeDay,cal,trouble,setFind}} find={find&&!v.eventOpen} openDay={day=>changeView('agenda',day)} rows={list}>
 {v.eventOpen&&e&&<section className="detail week-detail"><Meeting key={e.id} event={e} onClose={()=>{navigate({eventOpen:false});setFind(false)}}/></section>}
 </Week>:<div className="calendar-body grow">
 <section className="listcol agenda">
 <div className="scroller grow">
 <div className="week"><div className="row"><b>{offsetDate(v.day).toLocaleDateString('en-US',{month:'long',year:'numeric',timeZone:'UTC'})}</b><span className="grow"/><Btn kind="quiet" onClick={()=>changeDay(0)}>Today</Btn><Btn label="Previous week" icon="left" disabled={v.day<=-13} onClick={()=>changeDay(v.day-7)}/><Btn label="Next week" icon="right" disabled={v.day>20} onClick={()=>changeDay(v.day+7)}/></div>
 {!week&&<div className="days">{days.map(day=><button title={niceDate(day)} key={day} onClick={()=>changeDay(day)} aria-pressed={day===v.day} className={day===v.day?'today':''}><small>{['Mo','Tu','We','Th','Fr','Sa','Su'][((day+8)%7+7)%7]}</small><b>{offsetDate(day).getUTCDate()}</b><i className={list.some(e=>e.day===day)?'has-day':''}/></button>)}</div>}
 {week&&<small>{niceDate(days[0])} – {niceDate(days.at(-1))}</small>}</div>
 {cal.length>0&&trouble.map(r=><SourceNotice compact stale={r.stale} account={r.account} kind="cal" key={r.account}/>)}
 {!cal.length&&!narrow&&trouble.length>0&&<div className="empty-list">No events available</div>}
 {cal.length===0?(narrow?<Connect kind="cal" account={v.calScope}/>:trouble.length?null:<div className="empty-list">Connect a calendar</div>):<>
 {narrow&&<Btn kind="text" className="mobile-find" onClick={findTime}><Orb s={19}/>Find a time</Btn>}
 {rows.map((row,i)=><React.Fragment key={row.id}>
 {rows[i-1]?.day!==row.day&&<div className="sectionCap">{relative(row.day)} <span>{rows.filter(r=>r.day===row.day).length}</span></div>}
 <button className={'eventrow '+(e?.id===row.id&&(!narrow||v.detail)?'selected':'')} onClick={()=>navigate({eventId:row.id,day:row.day,detail:true,eventOpen:true})}>
 <time>{time(row.at).split(' ')[0]} <small>{time(row.at).split(' ')[1]}</small></time>
 <span className={'event-rule '+row.tag}/><span className="grow"><b>{row.title}</b><span className="row meta"><Badge id={row.account} short/>{row.duration} min</span>{row.invited&&<small className="green">Invite sent</small>}</span></button></React.Fragment>)}
 {!rows.length&&<div className="empty-list"><b>No events {week?'this week':v.day===0?'today':'on this day'}</b><Btn kind="soft" onClick={add} icon="plus">New meeting</Btn></div>}</>}
 </div>
 {!!cal.length&&<div className="listfoot"><button className="row" onClick={()=>ask('What’s on my calendar '+(v.day===0?'today':'on '+niceDate(v.day))+'?',{intent:'agenda',hint:{day:v.day,guests:[]}})}><Orb s={20}/>{v.day===0?'Plan my day':v.day<0?'Review this day':'Plan this day'}<span className="grow"/><I n="arrowNE" s={14}/></button></div>}
 </section>
 <section className="detail">{e?<Meeting key={e.id} event={e}/>:<><Top>Calendar</Top>{cal.length?<Empty icon="calendar2" title={niceDate(v.day,true)} text="There’s nothing on this calendar for this day."><Btn kind="soft" onClick={add}>Plan a meeting</Btn></Empty>:<Connect kind="cal" account={v.calScope}/>}</>}</section>
 </div>}
 </section>
}
export function briefFor(s,e,device){
 if(device==='phone')return {extra:[],text:briefStatus(s,device,e.id).shared||'',ask:''}
 const extra=selectedSources(s,e,device)
 const mail=s.mail.find(m=>m.id===e.source&&extra.some(i=>i.page==='inbox'&&i.id===m.id))
 const text=[e.note,...extra.map(i=>i.page==='tasks'?i.title+' — '+i.text:i.text)].filter(Boolean).join(' ')
 const release=extra.some(i=>i.key==='task-api')
 return {mail,extra,text:text||'Check the attendee list, then agree on the next step.',ask:release?'Who can confirm the production build before we announce a date?':mail?.id==='launch'?'Who will verify the final export and sign off on the launch?':'What decision should everyone leave with?'}
}
export function PhoneBrief({event}){
 const {s,device,change}=useDesk()
 const {host,ready,allowed,shared}=briefStatus(s,device,event.id)
 if(!host)return <p className="warning">This meeting is no longer shared.</p>
 const computer=s.devices[host].name
 return <>
  <h3>{shared?'Shared brief':ready?'Brief ready on '+computer:'Meeting prep'}</h3>
  {shared?<p className="multiline">{shared}</p>:<p>{ready?'The owner can review and share an excerpt from '+computer+'.':'The saved meeting and its sources stay on '+computer+'.'}</p>}
  {allowed?<><Btn kind="soft" icon="geniSpark" onClick={()=>change(d=>prepareBrief(d,device,event.id))}>{ready?'Request new brief':'Request brief'}</Btn>
   {shared&&<p className="note">A new request hides this excerpt until the owner shares again.</p>}</>:<p className="note">Enable brief requests on {computer} to prepare this meeting from your phone.</p>}
 </>
}
function BriefSharing({event,status,text,question}){
 const {s,device,change}=useDesk()
 const [review,setReview]=useState(null)
 const {id}=event
 const {allowed,shared,host,version,recipient}=status
 const canShare=allowed&&!!recipient
 const stale=review&&(review.rejected||review.version!==version||review.recipient!==recipient)
 function submit(value){
  const accepted=change(d=>shareBrief(d,device,id,version,value,review?.recipient))
  setReview(!accepted&&review?{...review,rejected:true}:null)
 }
 if(review)return <div className="rows">
  <Field title="Excerpt for the phone"><textarea aria-label="Excerpt for the phone" rows={5} maxLength={2400} value={review.excerpt} onChange={e=>setReview({...review,excerpt:e.target.value})}/></Field>
  <p className="note">Only this text will be shared. Private sources, questions and notes stay on the computer.</p>
  {stale&&<p className="warning" role="alert">{review.version!==version?'A new brief is ready. Cancel and review the new version.':'Phone access changed. Cancel and review sharing again.'}</p>}
  <div className="row wrap"><Btn kind="primary" disabled={!canShare||stale||!review.excerpt.trim()} onClick={()=>submit(review.excerpt)}>Share with phone</Btn><Btn kind="text" onClick={()=>setReview(null)}>Cancel</Btn></div>
 </div>
 return <>
  <p className="note" role="status">{shared?'An excerpt is shared. Preparing again makes the new brief private.':'Private on '+s.devices[host].name+'.'+(canShare?'':' Enable calendar sharing to send an excerpt.')}</p>
  <div className="row wrap">
   {shared?<Btn kind="outline" icon="lock" onClick={()=>submit(null)}>Stop sharing</Btn>:
    <Btn kind="soft" icon="phone" disabled={!canShare} onClick={()=>setReview({version,recipient,excerpt:[text,question].filter(Boolean).join('\n\n').slice(0,2400)})}>Share brief</Btn>}
   <Btn kind="text" icon="retry" disabled={!allowed} onClick={()=>change(d=>prepareBrief(d,device,id))}>Prepare again</Btn>
  </div>
 </>
}
function Meeting({event:e,onClose}){
 const {s,change,show,go,ask,device,openLive,browseGeni,geni}=useDesk()
 const {text,mail,extra,ask:question}=briefFor(s,e,device)
 const status=briefStatus(s,device,e.id),canPrepare=status.allowed
 const prepared=canPrepare&&status.ready,live=s.call?.id===e.id,here=live&&s.call.device===device
 const localKey=device+'-'+e.id,recap=s.recaps[e.id]

 return <>
 <Top><Badge id={e.account} short/><span className="grow"/>{!live&&<Btn icon="pencil" label="Edit meeting" onClick={()=>show('invite',{event:e,more:true})}>Edit</Btn>}{onClose&&<Btn label="Close meeting" icon="smallX" onClick={onClose}/>}</Top>
 <div className="scroller grow"><article className="content meeting">
 <div className="row eventtitle"><div className="date-stamp"><small>{offsetDate(e.day).toLocaleDateString('en-US',{month:'short',timeZone:'UTC'})}</small><b>{offsetDate(e.day).getUTCDate()}</b></div>
 <div className="grow"><h1>{e.title}</h1><p className="muted">{niceDate(e.day,true)}</p></div></div>
 <div className="facts"><div><I n="clock"/>{range(e.at,e.duration)} · Berlin</div><div><I n="calendar2"/>{accounts[e.account].address}</div><div><ThreadLink page="meetings" id={e.id}/></div>
 <div><I n="agents"/><People ids={['alex',...e.guests]} small/><span>{['You',...e.guests.map(w=>people[w].name.split(' ')[0])].join(', ')}</span></div></div>
 {e.invited&&<p className="green inline"><I n="checkCircle" s={16}/>Invite sent in preview</p>}
 <p className="bodytext">{e.note||'No agenda added.'}</p>
 <div className="row wrap">{device==='desk'&&!live&&!recap&&<MeetingActions event={e} disabled={!!s.call}/>} {!!mail&&<Btn kind="outline" onClick={()=>go('inbox',mail.id)} icon="mail">Source email</Btn>}</div>
 {device==='desk'&&s.call&&!live&&<div className="row wrap"><p className="muted">Finish the current meeting before starting another.</p><Btn kind="text" icon="arrowRight" onClick={openLive}>Return to meeting</Btn></div>}
 {live&&(here?<section className="block row"><DotLive/><span className="grow">{s.call.mode==='notes'?'Meeting notes in progress':'Live support in progress'}</span><Btn kind="soft" onClick={openLive}>Open live meeting</Btn></section>:<p className="block">Meeting in progress on {s.devices.pc.name}. The recap will appear here when it ends.</p>)}
 {recap?<section className="suggestion">
  <div className="suggestion-header"><Orb/>Meeting recap{device==='desk'&&<Btn icon="lock" kind="text" onClick={()=>browseGeni({record:e.id})}>Private session</Btn>}</div><p>{recap.summary}</p><p><b>{recap.action}</b></p>
 <RecapActions recap={recap}/><LocalTranscript recap={recap}/>
 </section>:device==='phone'?<section className="suggestion"><PhoneBrief event={e}/></section>:live&&!prepared?null:<section className="suggestion">
  <div className="suggestion-header"><Orb/>Meeting prep<span className="grow"/><Btn kind="text" icon="sliders" onClick={()=>show('sources',{event:e})}>Sources</Btn></div>
  {prepared?<><h3>What to cover</h3><p>{text}</p><Question brief={e} text={text}/><h3>One question to ask</h3><p>{question}</p><div className="row wrap meta"><I n="link" s={14}/>Invitation{extra.length?' and '+extra.length+(extra.length===1?' source':' sources'):''}</div><SourceLinks extra={extra}/><BriefSharing event={e} status={status} text={text} question={question}/></>:<><p>Geni will use this invitation{mail?' and the linked email from '+people[mail.who].name:''}.</p><Btn kind="soft" disabled={!canPrepare} onClick={()=>geni?ask('Prepare me for this meeting',{intent:'brief',eventId:e.id}):change(d=>prepareBrief(d,device,e.id))}>Prepare brief</Btn></>}
 </section>}
 {status.shared&&(recap||device==='desk'&&!canPrepare)&&<section className="block">
  <b>Shared brief</b><p className="multiline">{status.shared}</p>
  {device==='desk'&&<Btn kind="outline" icon="lock" onClick={()=>change(d=>shareBrief(d,device,e.id,status.version,null))}>Stop sharing</Btn>}
 </section>}
 {device==='desk'&&!here&&s.localNotes[localKey]&&<div className="block"><b>Private notes · This device</b><p className="multiline">{s.localNotes[localKey]}</p></div>}
 </article></div></>
}
function DotLive(){return <span className="dot teal"/>}

export function Invite({event,more}){
 const {s,change,go,close,notify,device}=useDesk()
 const [e,set]=useState(event),[moreTimes,setMore]=useState(!!more),[review,setReview]=useState(false)
 const patch=fields=>set(o=>({...o,...fields}))
 const err=conflict(s,e.day,e.at,e.duration,e.id,e.guests)
 const [pin,setPin]=useState(null)
 const [rejected,reject]=useState(false)
 const r=inspect(s,e.account,'cal')
 const op=e.id?'update':'create'
 const current=e.id&&s.events.find(item=>item.id===e.id&&item.account===e.account)
 const [original]=useState(()=>calendarVersion(current))
 const scope=writeReview(s,device,e.account,'cal',e.id?null:e.source)
 const sourceMissing=!e.id&&e.source&&!scope
 const stale=sourceMissing||e.id&&(!current||calendarVersion(current)!==original||s.call?.id===e.id)
 const writable=!rejected&&!!scope&&(!review||pin.review===scope)&&canAct(s,e.account,'cal',op,review?pin.version:r.version)
 const blocked=stale||!writable||err||!e.title.trim()||e.at<510||e.at+e.duration>1080
 const options=times(s,e.day,e.duration,e.id,e.guests)
 const existing=e.source&&s.events.find(i=>i.id!==e.id&&i.source===e.source&&i.invited)
 const peopleList=Object.keys(people).filter(id=>id!=='alex'&&(e.account==='personal'?id==='avery':id!=='avery'))
 function confirm(){
  if(existing){go('meetings',existing.id);return}
  if(blocked)return
  if(!review){setPin({version:r.version,review:scope});setReview(true);return}
  const copy={...e,id:e.id||uid(),tag:e.account==='personal'?'peach':'indigo',invited:!!e.guests.length}
  const accepted=change(d=>execute(d,{kind:'cal',account:e.account,action:op,...pin,item:copy,device,original}))
  if(!accepted){reject(true);return}
  go('meetings',copy.id,{day:copy.day})
  notify('Calendar updated · Preview')
 }
 const action=e.guests.length?(e.id?'Send update':'Send invite'):'Save event'
 return <Modal title={review?'Confirm calendar change':e.id?'Edit meeting':e.source?'Review invite':'New meeting'} close={close} className="invite" footer={<>
  <Btn onClick={()=>review?setReview(false):close()}>{review?'Back to edit':'Cancel'}</Btn>
  <Btn kind="primary" disabled={!!blocked&&!existing} onClick={confirm}>{existing?'Open existing meeting':review?action:e.guests.length?'Review recipients':'Review event'}<I n={review?'check':'arrowRight'} s={15}/></Btn>
 </>}>
 {!s.access[e.account].cal?<div className="warning">Calendar unavailable. Check the connection before saving.</div>:stale?<p role="alert" className="warning">{sourceMissing?'The original message is no longer available. Reopen it to review the invitation.':s.call?.id===e.id?'This meeting is in progress. Finish it before editing.':'This invitation changed. Reopen the meeting before editing.'}</p>:review?<div className="rows">
 <div className="reviewbox"><small>From {accounts[e.account].name}</small><b>{accounts[e.account].address}</b></div>
 <RouteLine account={e.account} kind="cal" write={writable}/>
 {!writable&&<p className="warning" role="alert">{rejected?'Nothing was saved. Close and reopen the meeting to review again.':'The connection or phone access changed. Go back to review again.'}</p>}
 <div><h2>{e.title}</h2><p>{niceDate(e.day,true)} · {range(e.at,e.duration)} · Berlin</p><p className="multiline">{e.note}</p></div>
 <b>{e.guests.length?'Recipients':'Only on your calendar'}</b>
 {e.guests.map(w=><div key={w} className="row"><Avatar who={w}/><div>{people[w].name}<small>{people[w].email}</small></div></div>)}
 {err&&<p className="warning">{err}. Go back and choose another time.</p>}
 <p className="note"><I n="shield"/>This approval covers one calendar change. This prototype won’t send anything.</p>
 </div>:<div className="rows">
 {!e.id&&!e.source&&s.access.work.cal&&s.access.personal.cal?<Field title="Calendar"><select value={e.account} onChange={x=>patch({account:x.target.value,guests:[]})}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name} · {a.address}</option>)}</select>{!!e.guests.length&&<small>Switching calendars clears the guest list.</small>}</Field>:<Badge id={e.account}/>}
 {!writable&&<p className="warning">{s.prefs.shared.worker==='Read only'?'Worker access is read only in Geni settings.':'This calendar connection is read only.'}</p>}
 <Field title="Meeting title"><input data-start value={e.title} onChange={x=>patch({title:x.target.value})} placeholder="What’s the meeting about?"/></Field>
 <div><div className="field-title">Guests</div><div className="row wrap">
 {peopleList.map(k=><button className={'guest '+(e.guests.includes(k)?'added':'')} key={k} aria-pressed={e.guests.includes(k)} onClick={()=>patch({guests:e.guests.includes(k)?e.guests.filter(w=>w!==k):[...e.guests,k]})}><Avatar who={k} size={21}/>{people[k].name.split(' ')[0]}<I n={e.guests.includes(k)?'check':'plus'} s={12}/></button>)}</div></div>
 <div className="row timeset"><Field title="Date"><select value={e.day} onChange={x=>patch({day:+x.target.value})}>{Array.from({length:31},(_,d)=><option key={d} value={d}>{niceDate(d)}</option>)}</select></Field>
 <Field title="Duration"><select value={e.duration} onChange={x=>patch({duration:+x.target.value})}>{[15,30,45,60].map(m=><option key={m} value={m}>{m} min</option>)}</select></Field></div>
 <div><div className="row"><I n="clock" s={16}/><b>{range(e.at,e.duration)}</b><span className="meta">Berlin</span><span className="grow"/><Btn kind="text" onClick={()=>setMore(!moreTimes)}>{moreTimes?'Hide times':'Change time'}</Btn></div>
 {err||e.at<510||e.at+e.duration>1080?<div className="warning">{err||'Outside meeting hours'}. Choose a different time.</div>:<div className="green inline meta"><I n="check" s={14}/>Free on {s.access.work.cal&&s.access.personal.cal?'both calendars':'the connected calendar'}{e.guests.length?' and for guests':''}</div>}
 {Object.keys(s.bindings).filter(id=>s.bindings[id].cal&&!s.access[id].cal).map(id=><div key={id} className="warning">I couldn’t check availability on the {accounts[id].name} calendar.</div>)}
 {(moreTimes||!!err||e.at<510||e.at+e.duration>1080)&&<div className="timegrid">{options.map(o=><button className={o.at===e.at?'chosen':''} aria-pressed={o.at===e.at} key={o.at} disabled={!!o.reason} title={o.reason||time(o.at)} onClick={()=>patch({at:o.at})}>{time(o.at)}{o.reason&&<small>{o.reason}</small>}</button>)}</div>}</div>
 <Field title="Agenda"><textarea rows={2} placeholder="What should everyone prepare?" value={e.note} onChange={x=>patch({note:x.target.value})}/></Field>
 </div>}
 </Modal>
}
