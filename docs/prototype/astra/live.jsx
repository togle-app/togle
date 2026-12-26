import React,{useState,useEffect,useRef} from 'react'
import {appointments,people,accounts,range,relative,uid,visible} from './model'
import {useDesk,Btn,I,Orb,Avatar,People,Field} from './ui'
import {canSupportMeeting,elapsed,meetingClock,pauseMeeting,scriptFor,liveAnswer,askMeeting,continueWithNotes,finishMeeting,setMeetingAI,studioUnavailable} from './live'
import {hasPro,serviceReady} from './plans'
import {RecapActions} from './goals.jsx'

const clock=seconds=>[Math.floor(seconds/60),seconds%60].map(v=>String(v).padStart(2,'0')).join(':')

export function MeetingActions({event,disabled=false,panel=false}){
 const {s,show,change,device}=useDesk()
 const live=serviceReady(s)
 const start=mode=>show('notes',{mode,event:event||{id:uid(),title:'Unscheduled meeting',guests:[],account:'work',adhoc:true}})
 return <>
  {live&&panel&&!s.liveAI?<><h3>Connect live AI</h3><p>For private answers, connect a meeting AI account. You can start notes without one.</p>
   <Btn kind="primary" icon="plug" disabled={disabled} onClick={()=>change(d=>setMeetingAI(d,device,true))}>Connect sample account</Btn></>:
   live&&<Btn icon="video" kind="primary" disabled={disabled} onClick={()=>start('live')}>Start live support</Btn>}
  <Btn icon="mic" kind={live?'outline':'primary'} disabled={disabled} onClick={()=>start('notes')}>Start notes</Btn>
  {!hasPro(s)&&<Btn icon="lock" kind="text" disabled={disabled} onClick={()=>show('plan',{feature:'live'})}>Ask privately</Btn>}
  {hasPro(s)&&!live&&<small>Live answers are temporarily unavailable. Notes still work.</small>}
 </>
}

export function LocalTranscript({recap}){
 const {s,device}=useDesk()
 if(device!=='desk'||!s.meetingHistory.some(record=>record.id===recap.event.id))return null
 const rows=scriptFor(recap.event).rows.filter(([at])=>at<=recap.seconds)
 return <details className="local-transcript"><summary>Transcript on this computer</summary>
  <Transcript rows={rows} names={s.prefs.desk.speakerNames}/></details>
}

function Ready(){
 const {s,device,v,show,browseGeni}=useDesk()
 const events=appointments(s).filter(e=>!s.recaps[e.id]&&(e.day>0||e.day===0&&e.at+e.duration>=555))
 const [id,select]=useState(v.page==='meetings'&&v.eventOpen?v.eventId:events[0]?.id)
 const e=events.find(item=>item.id===id)
 const missing=!!id&&!e
 const recap=s.recaps[s.lastMeeting]
 const [newCall,setNew]=useState(false)
 if(recap&&!newCall)return <div className="scroller live-body">
 <div className="live-tag"><I n="checkCircle" s={16}/>Meeting finished · {clock(recap.seconds)}</div>
 <h2>{recap.event.title}</h2>
 <section className="live-card"><h3>Recap</h3><p>{recap.summary}</p>
 <h3>Suggested follow-up</h3><p>{recap.action}</p>
 <RecapActions recap={recap}/><LocalTranscript recap={recap}/></section>
 {s.localNotes[device+'-'+s.lastMeeting]&&<div className="live-card"><h3>Private notes · This device</h3><p className="multiline">{s.localNotes[device+'-'+s.lastMeeting]}</p></div>}
 <div className="row wrap"><Btn kind="outline" icon="plus" onClick={()=>setNew(true)}>New meeting</Btn>
 <Btn kind="text" icon="lock" onClick={()=>browseGeni({record:s.lastMeeting})}>Private session</Btn></div></div>
 return <div className="scroller live-body">
 <div className="live-intro"><span><I n="mic" s={24}/></span><h2>Meeting support</h2><p>Follow the transcript, take private notes and review next steps.</p></div>
 <div className="live-card">
 <Field title="Meeting"><select aria-label="Meeting" value={id||''} onChange={ev=>select(ev.target.value)}>
 {missing&&<option disabled value={id}>Meeting unavailable</option>}
 <option value="">Unscheduled meeting</option>{events.map(m=><option key={m.id} value={m.id}>{m.title}</option>)}</select></Field>
 {missing?<p className="warning" role="alert">That meeting is unavailable. Choose another meeting or select an unscheduled meeting.</p>:e?<><div className="row meta"><I n="clock"/>{relative(e.day)} · {range(e.at,e.duration)}</div>
 <div className="row meta"><People ids={['alex',...e.guests]} small/>{accounts[e.account].name}</div><p>{e.note}</p></>:<p>Start without a calendar invitation. No event will be added.</p>}
 {serviceReady(s)&&s.liveAI&&<div className="row live-provider"><I n="mic" s={16}/><b className="grow">{s.liveAI.name} · {s.liveAI.label}</b><Btn kind="text" onClick={()=>show('settings',{tab:'account'})}>Manage</Btn></div>}
 <MeetingActions event={e} disabled={missing} panel/></div>
 <Btn kind="text" icon="history" onClick={()=>browseGeni({section:'live'})}>Live session history</Btn>
 <small className="note"><I n="lock"/>This preview uses sample speech. Your microphone stays off.</small></div>
}

function Transcript({rows,names}){
 const ref=useRef()
 const follow=useRef(true)
 useEffect(()=>{
  if(follow.current&&ref.current)ref.current.scrollTop=ref.current.scrollHeight
 },[rows.length])
 return <div ref={ref} className="live-transcript scroller" role="log" aria-label="Live transcript" onScroll={e=>{const node=e.currentTarget;follow.current=node.scrollHeight-node.scrollTop-node.clientHeight<36}}>
 {rows.map(([at,who,text])=><div className="speech" key={at}>
 {names?<Avatar who={who} size={25}/>:<I n="mic" s={15}/>}
 <div className="grow"><b>{names?people[who].name:'Speaker '+(1+rows.findIndex(r=>r[1]===who))}</b><small>{clock(at)}</small><p>{text}</p></div></div>)}
 </div>
}

function Support({call}){
 const {device,change,s,show}=useDesk()
 const pref=s.prefs[device]
 const timeline=useRef(null)
 function timestamp(){
  timeline.current=meetingClock(call,Date.now(),timeline.current)
  return timeline.current.at
 }
 const [now,tick]=useState(timestamp)
 const live=call.mode==='live'&&serviceReady(s)
 const view=!live&&call.view==='ask'?'transcript':call.view,question=call.draft
 function patch(data){
  change(d=>{if(d.call?.id===call.id&&d.call.device===device)Object.assign(d.call,data)})
 }
 const answers=useRef()
 const event=call.event
 const key=device+'-'+event.id
 const paused=call.paused!=null
 const available=canSupportMeeting(s)
 const seconds=elapsed(call,now)
 useEffect(()=>{
  if(paused)return
  tick(timestamp())
  const timer=setInterval(()=>tick(timestamp()),1000)
  return()=>clearInterval(timer)
 },[paused])
 useEffect(()=>{if(answers.current)answers.current.scrollTop=answers.current.scrollHeight},[view,call.questions.length])
 const rows=scriptFor(event).rows.filter(([at])=>at<=seconds)
 function send(text){
  if(live&&available)change(d=>d.call?.id===event.id&&askMeeting(d,device,seconds,text))
 }
 function fallback(){
  const at=timestamp()
  change(d=>d.call?.id===event.id&&continueWithNotes(d,device,at))
 }
 function finish(){
  const at=timestamp()
  change(d=>{if(d.call?.id===event.id)finishMeeting(d,device,at)})
 }
 return <>
 <div className="call-head">
 <div className="row"><div className={'live-tag grow '+(paused?'paused':'')}><i/>{paused?'Paused':'Live'} <time>{clock(seconds)}</time></div>
 <Btn kind="quiet" disabled={paused&&!available} onClick={()=>{const at=timestamp();change(d=>{if(d.call?.id===event.id)pauseMeeting(d,device,at)})}}>{paused?'Resume':'Pause'}</Btn>
 <Btn kind="outline" className="end-support" onClick={finish}>Finish</Btn></div>
 <h2 className="ellipsis">{event.title}</h2>
 {studioUnavailable(s,call.input)?<div className="warning" role="status">Togle Microphone disconnected. Capture paused. Reconnect Studio to resume with the same input, or finish this meeting.
  <Btn kind="text" onClick={()=>show('settings',{tab:'account'})}>Review Studio</Btn></div>:
  !s.live.pc?<p className="warning" role="status">Computer offline. Reconnect to resume. You can still take notes or finish.</p>:
  !available?<div className="warning" role="status">Live answers are unavailable. Your notes are safe.
   <Btn kind="text" onClick={fallback}>Continue with notes</Btn></div>:
  call.input==='Togle Microphone'&&<div className="row wrap"><small className="grow">Togle Microphone · {call.studioAttached?'Connected in preview':'Released while paused'}</small><Btn kind="text" onClick={()=>show('settings',{tab:'account'})}>Review Studio</Btn></div>}
 <div className="row meta"><People ids={['alex',...event.guests]} small/><span className="ellipsis">{call.mode==='notes'?'Local notes':call.provider.name} · Sample speech · Mic off</span></div>
 </div>
 <div role="group" aria-label="Meeting view" className="live-tabs">{[['transcript','Transcript'],['ask','Ask privately'],['notes','Notes']].filter(([id])=>id!=='ask'||live).map(([id,label])=><button key={id} aria-pressed={view===id} onClick={()=>patch({view:id})}>{label}</button>)}</div>
 {view==='notes'?<div className="scroller grow live-notes"><Field title="Private notes on this device"><textarea autoFocus rows={8} placeholder="Type a decision or action item…" value={s.localNotes[key]||''} onChange={e=>{const value=e.target.value;change(d=>{d.localNotes[key]=value})}}/></Field><small>Private notes stay out of the shared recap.</small></div>:<>
 {view==='transcript'?<Transcript rows={rows} names={pref.speakerNames}/>:<div className="scroller grow live-answers" ref={answers}>
 {!call.questions.length&&<div className="live-empty"><Orb s={34}/><h3>Ask about the discussion</h3><p>Only you see these answers.</p></div>}
 {call.questions.map(({text,reply},i)=><div key={i}><div className="ask-bubble">{text}</div><p><Orb s={20}/> {reply}</p></div>)}
 </div>}
 {live&&<div className="live-help">
 {view==='transcript'&&available&&pref.liveHints&&<div className="live-tip"><b><Orb s={18}/> What to ask next</b><p>{liveAnswer(event,seconds,'Suggest')}</p></div>}
 <div className="row wrap"><button disabled={!available} onClick={()=>send('Catch me up')}>Catch me up</button><button disabled={!available} onClick={()=>send('Next steps')}>Next steps</button>
 {call.release&&<button disabled={!available} onClick={()=>send('Release status')}>Release status</button>}</div>
 <div className="row live-compose"><input aria-label="Ask about this meeting" placeholder="Ask privately…" value={question} onChange={e=>patch({draft:e.target.value})} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing)send(question)}}/><Btn kind="send" icon="arrowUp" label="Ask about meeting" disabled={!available||!question.trim()} onClick={()=>send(question)}/></div></div>}
 </>}
 </>
}

export function LiveMeeting(){
 const {s,device,notify}=useDesk()
 const previous=useRef(s.call?.id)
 useEffect(()=>{
  if(!s.call&&previous.current&&previous.current===s.lastMeeting&&s.recaps[s.lastMeeting])notify('Meeting recap ready')
  previous.current=s.call?.id
 },[s.call?.id,s.lastMeeting])
 if(device!=='desk')return null
 if(!s.call)return <Ready/>
 return <Support call={s.call} key={s.call.id}/>
}
