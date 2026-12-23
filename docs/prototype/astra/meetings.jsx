import React,{useState} from 'react'
import {AgentTag,RouteLine,problem} from './agents'
import {canAct,inspect,execute} from './mcp'
import {selectedSources,SourceLinks} from './sources'
import {accounts,people,visible,relative,niceDate,offsetDate,appointments,conflict,range,time,times,scheduleDefaults,uid} from './model'
import {Week} from './week'
import {savePreference} from './projects'
import {Connect} from './inbox'
import {useDesk,MobileActions,Top,I,Choice,Seg,Btn,Empty,Badge,Avatar,People,Orb,Field,Modal,Toggle} from './ui'

export function Meetings(){
 const {s,v,narrow,navigate,show,device,ask,remain,small}=useDesk()
 const [find,setFind]=useState(false)
 const week=v.calMode==='week'
 const days=Array.from({length:7},(_,i)=>v.day-(((v.day+8)%7+7)%7)+i)
 const list=appointments(s).filter(e=>v.calScope==='all'||e.account===v.calScope)
 const rows=list.filter(e=>week?days.includes(e.day):e.day===v.day)
 const e=rows.find(e=>e.id===v.eventId)||rows.find(e=>e.day===v.day)||rows[0]
 const cal=Object.keys(s.access).filter(id=>s.access[id].cal&&(v.calScope==='all'||v.calScope===id))
 React.useEffect(()=>{if(e?.id!==v.eventId)navigate({eventId:e?.id})},[e?.id,v.eventId])
 const changeDay=day=>navigate({day,eventId:null,eventOpen:false,detail:!narrow})
 function add(){
  if(!cal.length)return ask('Find an agent for my calendar',{intent:'connect',feature:'cal',account:v.calScope==='all'?null:v.calScope,resume:'schedule'})
  const draft={...scheduleDefaults(),title:'',guests:[],account:cal[0],day:Math.max(0,v.day)}
  draft.at=times(s,draft.day,30,null,[]).find(x=>!x.reason&&x.at>=600)?.at||840
  show('invite',{event:draft,more:true})
 }
 const trouble=Object.keys(accounts).map(id=>inspect(s,id,'cal')).filter(r=>r.id&&r.issue&&(v.calScope==='all'||v.calScope===r.account))
 const wide=!narrow&&remain-(small?62:246)>=745
 const grid=wide&&week&&cal.length>0
 function changeView(calMode,day=v.day){
  savePreference('calendar.'+device,calMode)
  setFind(false)
  navigate({day,calMode,eventOpen:false,detail:!narrow})
 }
 function findTime(){
  if(grid){
   navigate({eventOpen:false})
   setFind(!find||v.eventOpen)
  }else ask(cal[0]==='work'?'Find a time with Maya and Leo':'Find a time with Avery',{intent:'schedule',account:cal[0],hint:{guests:cal[0]==='work'?['maya','leo']:['avery']}})
 }
 const choose=<Choice label="Calendar account" options={[['all','All accounts'],['work','Work'],['personal','Personal']]} value={v.calScope} set={calScope=>{navigate({calScope,eventOpen:false,eventId:null,detail:!narrow});setFind(false)}}/>
 return <section className="calendar-page grow">
 {(!narrow||!v.detail)&&<header className="calendar-header">
 <div className="row"><h1>Calendar</h1>{!narrow&&choose}<span className="grow"/>
 {!narrow&&cal.length>0&&<Btn kind={grid&&find&&!v.eventOpen?'soft':'outline'} onClick={findTime}><Orb s={18}/>Find a time</Btn>}
 <Btn icon="sliders" label="Calendar settings" onClick={()=>show('settings')}/>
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
 {trouble.map(r=><button className="warning box-link" key={r.account} onClick={()=>ask('Check my '+accounts[r.account].name+' calendar agent',{intent:'connect',feature:'cal',account:r.account,resume:'agenda'})}><I n="alert" s={16}/><span>{accounts[r.account].name} · {problem(r)}</span><I n="right" s={14}/></button>)}
 {cal.length===0?(narrow?<Connect kind="cal" account={v.calScope}/>:<div className="empty-list">Choose a calendar agent</div>):<>
 {narrow&&<Btn kind="text" className="mobile-find" onClick={findTime}><Orb s={19}/>Find a time</Btn>}
 {rows.map((row,i)=><React.Fragment key={row.id}>
 {rows[i-1]?.day!==row.day&&<div className="sectionCap">{relative(row.day)} <span>{rows.filter(r=>r.day===row.day).length}</span></div>}
 <button className={'eventrow '+(e?.id===row.id&&(!narrow||v.detail)?'selected':'')} onClick={()=>navigate({eventId:row.id,day:row.day,detail:true,eventOpen:true})}>
 <time>{time(row.at).split(' ')[0]} <small>{time(row.at).split(' ')[1]}</small></time>
 <span className={'event-rule '+row.tag}/><span className="grow"><b>{row.title}</b><span className="row meta"><Badge id={row.account} short/>{row.duration} min</span>{row.invited&&<small className="green">Invite sent</small>}</span></button></React.Fragment>)}
 {!rows.length&&<div className="empty-list"><b>No events {week?'this week':v.day===0?'today':'on this day'}</b><Btn kind="soft" onClick={add} icon="plus">New meeting</Btn></div>}</>}
 </div>
 <div className="listfoot"><button className="row" onClick={()=>ask('What’s on my calendar?',{intent:'agenda'})}><Orb s={20}/>Plan my day<span className="grow"/><I n="arrowNE" s={14}/></button></div>
 </section>
 <section className="detail">{e?<Meeting key={e.id} event={e}/>:<><Top>Calendar</Top>{cal.length?<Empty icon="calendar2" title={niceDate(v.day,true)} text="There’s nothing on this calendar for this day."><Btn kind="soft" onClick={add}>Plan a meeting</Btn></Empty>:<Connect kind="cal" account={v.calScope}/>}</>}</section>
 </div>}
 </section>
}
export function briefFor(s,e,device){
 const extra=selectedSources(s,e,device)
 const mail=s.mail.find(m=>m.id===e.source&&extra.some(i=>i.page==='inbox'&&i.id===m.id))
 const text=[e.note,...extra.map(i=>i.page==='tasks'?i.title+' — '+i.text:i.text)].filter(Boolean).join(' ')
 return {mail,extra,text:text||'Check the attendee list, then agree on the next step.',ask:mail?.id==='launch'?'Who will verify the final export and sign off on the launch?':'What decision should everyone leave with?'}
}
function Meeting({event:e,onClose}){
 const {s,change,show,go,ask,device,notify}=useDesk()
 const {text,mail,extra,ask:question}=briefFor(s,e,device)
 const prepared=!!s.briefs[e.id],live=s.call?.id===e.id,here=live&&s.call.device===device
 const localKey=device+'-'+e.id,recap=s.recaps[e.id],task=s.tasks.find(t=>t.meeting===e.id&&visible(s,device,t.host))
 function end(){
  change(d=>{
   d.call=null
   d.recaps[e.id]={summary:e.source==='launch'?'The team agreed to check one last export before confirming a release date.':'The team reviewed “'+e.title+'” and agreed to share next steps.',device,action:e.source==='launch'?'Confirm the final CSV export with Leo':'Send a follow-up for '+e.title}
   if(!d.suggestions.some(t=>t.meeting===e.id)&&!task)d.suggestions.unshift({id:'recap-'+e.id,meeting:e.id,account:e.account,title:d.recaps[e.id].action,detail:'From '+e.title})
  });notify('Sample recap ready')
 }
 return <>
 <Top><Badge id={e.account} short/><span className="grow"/>{!live&&<Btn icon="pencil" label="Edit meeting" onClick={()=>show('invite',{event:e,more:true})}>Edit</Btn>}<Btn icon="geniSpark" kind="soft" onClick={()=>ask('Prepare me for this meeting',{intent:'brief',eventId:e.id})}>Ask Geni</Btn>{onClose&&<Btn label="Close meeting" icon="smallX" onClick={onClose}/>}</Top>
 <div className="scroller grow"><article className="content meeting">
 <div className="row eventtitle"><div className="date-stamp"><small>{offsetDate(e.day).toLocaleDateString('en-US',{month:'short',timeZone:'UTC'})}</small><b>{offsetDate(e.day).getUTCDate()}</b></div>
 <div className="grow"><h1>{e.title}</h1><p className="muted">{niceDate(e.day,true)}</p></div></div>
 <div className="facts"><div><I n="clock"/>{range(e.at,e.duration)} · Berlin</div><div><I n="calendar2"/>{accounts[e.account].address}</div><div><I n="agents"/><AgentTag account={e.account} kind="cal"/></div>
 <div><I n="agents"/><People ids={['alex',...e.guests]} small/><span>{['You',...e.guests.map(w=>people[w].name.split(' ')[0])].join(', ')}</span></div></div>
 {e.invited&&<p className="green inline"><I n="checkCircle" s={16}/>Invite sent in preview</p>}
 <p className="bodytext">{e.note||'No agenda added.'}</p>
 <div className="row wrap">{!live&&!recap&&<Btn kind="primary" icon="video" disabled={!!s.call} onClick={()=>show('notes',{event:e})}>Start meeting notes</Btn>}{!!mail&&<Btn kind="outline" onClick={()=>go('inbox',mail.id)} icon="mail">Source email</Btn>}</div>
 {s.call&&!live&&<div className="row wrap"><p className="muted">Finish the current meeting before starting another.</p><Btn kind="text" icon="arrowRight" onClick={()=>go('meetings',s.call.id)}>Return to meeting</Btn></div>}
 {live&&(here?<section className="block rows"><div className="row"><DotLive/> Notes in progress <span className="grow"/><Btn kind="outline" onClick={end}>Finish</Btn></div><Field title="Private notes on this device"><textarea rows="4" placeholder="Type a decision or an action item…" value={s.localNotes[localKey]||''} onChange={x=>change(d=>{d.localNotes[localKey]=x.target.value})}/></Field><small>This demo uses a sample recap. It never captures audio.</small></section>:<p className="block">Notes are open on the other device. Private notes stay there.</p>)}
 {recap?<section className="suggestion">
  <div className="suggestion-header"><Orb/>Meeting recap</div><p>{recap.summary}</p><p><b>{recap.action}</b></p>
  <Btn kind="soft" icon="tasks" onClick={()=>task?go('tasks',task.id):show('newTask',{suggestion:{id:'recap-'+e.id,title:recap.action,account:e.account,meeting:e.id}})}>{task?'Open task':'Add to Tasks'}</Btn>
 </section>:<section className="suggestion">
  <div className="suggestion-header"><Orb/>Meeting prep<span className="grow"/><Btn kind="text" icon="sliders" onClick={()=>show('sources',{event:e})}>Sources</Btn></div>
  {prepared?<><h3>What to cover</h3><p>{text}</p><h3>One question to ask</h3><p>{question}</p><div className="row wrap meta"><I n="link" s={14}/>Invitation{extra.length?' and '+extra.length+(extra.length===1?' source':' sources'):''}</div><SourceLinks extra={extra}/></>:<><h3>Get a quick brief</h3><p>Geni will use this invitation{mail?' and the linked email from '+people[mail.who].name:''}.</p><Btn kind="soft" onClick={()=>change(d=>{d.briefs[e.id]=true})}>Prepare with Geni<I n="arrowRight" s={14}/></Btn></>}
 </section>}
 {!here&&s.localNotes[localKey]&&<div className="block"><b>Private notes · This device</b><p className="multiline">{s.localNotes[localKey]}</p></div>}
 </article></div></>
}
function DotLive(){return <span className="dot teal"/>}

export function Invite({event,more}){
 const {s,change,go,close,notify,ask}=useDesk()
 const [e,set]=useState(event),[moreTimes,setMore]=useState(!!more),[review,setReview]=useState(false)
 const patch=fields=>set(o=>({...o,...fields}))
 const err=conflict(s,e.day,e.at,e.duration,e.id,e.guests)
 const [pin,setPin]=useState(null)
 const r=inspect(s,e.account,'cal')
 const op=e.id?'update':'create'
 const writable=canAct(s,e.account,'cal',op,review?pin:r.version)
 const blocked=!writable||err||!e.title.trim()||e.at<510||e.at+e.duration>1080
 const options=times(s,e.day,e.duration,e.id,e.guests)
 const existing=e.source&&s.events.find(i=>i.id!==e.id&&i.source===e.source&&i.invited)
 const peopleList=Object.keys(people).filter(id=>id!=='alex'&&(e.account==='personal'?id==='avery':id!=='avery'))
 function confirm(){
  if(existing){go('meetings',existing.id);return}
  if(blocked)return
  if(!review){setPin(r.version);setReview(true);return}
  const copy={...e,id:e.id||uid(),tag:e.account==='personal'?'peach':'indigo',invited:!!e.guests.length}
  change(d=>{execute(d,{kind:'cal',account:e.account,action:op,version:pin,item:copy})})
  go('meetings',copy.id,{day:copy.day})
  notify('Calendar updated via '+r.name+' · Preview')
 }
 const action=e.guests.length?(e.id?'Send update':'Send invite'):'Save event'
 return <Modal title={review?'Confirm calendar change':e.id?'Edit meeting':e.source?'Review invite':'New meeting'} close={close} className="invite" footer={<>
  <Btn onClick={()=>review?setReview(false):close()}>{review?'Back to edit':'Cancel'}</Btn>
  <Btn kind="primary" disabled={!!blocked&&!existing} onClick={confirm}>{existing?'Open existing meeting':review?action:e.guests.length?'Review recipients':'Review event'}<I n={review?'check':'arrowRight'} s={15}/></Btn>
 </>}>
 {!s.access[e.account].cal?<div className="warning">Calendar agent unavailable. Check the agent before saving.</div>:review?<div className="rows">
 <div className="reviewbox"><small>From {accounts[e.account].name}</small><b>{accounts[e.account].address}</b></div>
 <RouteLine account={e.account} kind="cal" write={writable}/>
 {!writable&&<p className="warning">The calendar agent changed. Go back to review again.</p>}
 <div><h2>{e.title}</h2><p>{niceDate(e.day,true)} · {range(e.at,e.duration)} · Berlin</p><p className="multiline">{e.note}</p></div>
 <b>{e.guests.length?'Recipients':'Only on your calendar'}</b>
 {e.guests.map(w=><div key={w} className="row"><Avatar who={w}/><div>{people[w].name}<small>{people[w].email}</small></div></div>)}
 {err&&<p className="warning">{err}. Go back and choose another time.</p>}
 <p className="note"><I n="shield"/>This approval covers one calendar change. This prototype won’t send anything.</p>
 </div>:<div className="rows">
 {!e.id&&!e.source&&s.access.work.cal&&s.access.personal.cal?<Field title="Calendar"><select value={e.account} onChange={x=>patch({account:x.target.value,guests:[]})}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name} · {a.address}</option>)}</select>{!!e.guests.length&&<small>Switching calendars clears the guest list.</small>}</Field>:<div className="row wrap"><Badge id={e.account}/><span className="grow"/><span className="meta">{r.name}</span></div>}
 {!writable&&<p className="warning">This calendar agent can only read events.</p>}
 <Field title="Meeting title"><input data-start value={e.title} onChange={x=>patch({title:x.target.value})} placeholder="What’s the meeting about?"/></Field>
 <div><div className="field-title">Guests</div><div className="row wrap">
 {peopleList.map(k=><button className={'guest '+(e.guests.includes(k)?'added':'')} key={k} aria-pressed={e.guests.includes(k)} onClick={()=>patch({guests:e.guests.includes(k)?e.guests.filter(w=>w!==k):[...e.guests,k]})}><Avatar who={k} size={21}/>{people[k].name.split(' ')[0]}<I n={e.guests.includes(k)?'check':'plus'} s={12}/></button>)}</div></div>
 <div className="row timeset"><Field title="Date"><select value={e.day} onChange={x=>patch({day:+x.target.value})}>{Array.from({length:31},(_,d)=><option key={d} value={d}>{niceDate(d)}</option>)}</select></Field>
 <Field title="Duration"><select value={e.duration} onChange={x=>patch({duration:+x.target.value})}>{[15,30,45,60].map(m=><option key={m} value={m}>{m} min</option>)}</select></Field></div>
 <div><div className="row"><I n="clock" s={16}/><b>{range(e.at,e.duration)}</b><span className="meta">Berlin</span><span className="grow"/><Btn kind="text" onClick={()=>setMore(!moreTimes)}>{moreTimes?'Hide times':'Change time'}</Btn></div>
 {err||e.at<510||e.at+e.duration>1080?<div className="warning">{err||'Outside meeting hours'}. Choose a different time.</div>:<div className="green inline meta"><I n="check" s={14}/>Free on {s.access.work.cal&&s.access.personal.cal?'both calendars':'the connected calendar'}{e.guests.length?' and for guests':''}</div>}
 {Object.keys(s.bindings).filter(id=>s.bindings[id].cal&&!s.access[id].cal).map(id=><div key={id} className="warning">{accounts[id].name} availability is missing while its agent is unavailable.</div>)}
 {(moreTimes||!!err||e.at<510||e.at+e.duration>1080)&&<div className="timegrid">{options.map(o=><button className={o.at===e.at?'chosen':''} aria-pressed={o.at===e.at} key={o.at} disabled={!!o.reason} title={o.reason||time(o.at)} onClick={()=>patch({at:o.at})}>{time(o.at)}{o.reason&&<small>{o.reason}</small>}</button>)}</div>}</div>
 <Field title="Agenda"><textarea rows={2} placeholder="What should everyone prepare?" value={e.note} onChange={x=>patch({note:x.target.value})}/></Field>
 </div>}
 </Modal>
}
