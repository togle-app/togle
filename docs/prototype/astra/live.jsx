import React,{useState,useEffect,useRef} from 'react'
import {appointments,people,accounts,range,relative,uid,visible} from './model'
import {useDesk,Btn,I,Orb,Avatar,People,Field} from './ui'
import {elapsed,pauseMeeting,scriptFor,liveAnswer,finishMeeting} from './live'

const clock=seconds=>[Math.floor(seconds/60),seconds%60].map(v=>String(v).padStart(2,'0')).join(':')

function Ready(){
 const {s,device,v,show,go}=useDesk()
 const events=appointments(s).filter(e=>!s.recaps[e.id]&&(e.day>0||e.at+e.duration>=555))
 const [id,select]=useState(v.page==='meetings'&&v.eventOpen?v.eventId:events[0]?.id)
 const e=events.find(item=>item.id===id)
 const recap=s.recaps[s.lastMeeting]
 const [newCall,setNew]=useState(false)
 const task=recap&&s.tasks.find(t=>t.meeting===recap.event.id&&visible(s,device,t.host))
 if(recap&&!newCall)return <div className="scroller live-body">
 <div className="live-tag"><I n="checkCircle" s={16}/>Meeting finished · {clock(recap.seconds)}</div>
 <h2>{recap.event.title}</h2>
 <section className="live-card"><h3>Recap</h3><p>{recap.summary}</p>
 <h3>Suggested follow-up</h3><p>{recap.action}</p>
 <Btn kind="soft" icon="tasks" onClick={()=>task?go('tasks',task.id):show('newTask',{suggestion:{id:'recap-'+recap.event.id,title:recap.action,account:recap.event.account,meeting:recap.event.id}})}>{task?'Open task':'Add to Tasks'}</Btn></section>
 {s.localNotes[device+'-'+s.lastMeeting]&&<div className="live-card"><h3>Private notes · This device</h3><p className="multiline">{s.localNotes[device+'-'+s.lastMeeting]}</p></div>}
 <Btn kind="outline" icon="plus" onClick={()=>setNew(true)}>New meeting</Btn></div>
 return <div className="scroller live-body">
 <div className="live-intro"><span><I n="mic" s={24}/></span><h2>Meeting support</h2><p>Follow the discussion, catch up privately and keep track of decisions.</p></div>
 <div className="live-card">
 <Field title="Meeting"><select aria-label="Meeting" value={e?.id||''} onChange={ev=>select(ev.target.value)}>
 <option value="">Unscheduled meeting</option>{events.map(m=><option key={m.id} value={m.id}>{m.title}</option>)}</select></Field>
 {e?<><div className="row meta"><I n="clock"/>{relative(e.day)} · {range(e.at,e.duration)}</div>
 <div className="row meta"><People ids={['alex',...e.guests]} small/>{accounts[e.account].name}</div><p>{e.note}</p></>:<p>Start without a calendar invitation. No event will be added.</p>}
 <Btn icon="mic" kind="primary" onClick={()=>show('notes',{event:e||{id:uid(),title:'Unscheduled meeting',guests:[],account:'work',adhoc:true}})}>Start live support</Btn></div>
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
 const {device,change,s,notify}=useDesk()
 const pref=s.prefs[device]
 const [now,tick]=useState(Date.now)
 const view=call.view,question=call.draft
 function patch(data){
  change(d=>{if(d.call?.id===call.id&&d.call.device===device)Object.assign(d.call,data)})
 }
 const answers=useRef()
 const event=call.event
 const key=device+'-'+event.id
 const paused=call.paused!=null
 const seconds=elapsed(call,now)
 useEffect(()=>{
  if(paused)return
  tick(Date.now())
  const timer=setInterval(()=>tick(Date.now()),1000)
  return()=>clearInterval(timer)
 },[paused])
 useEffect(()=>{if(answers.current)answers.current.scrollTop=answers.current.scrollHeight},[view,call.questions.length])
 const rows=scriptFor(event).rows.filter(([at])=>at<=seconds)
 function send(text){
  if(!text.trim())return
  const reply=liveAnswer(event,seconds,text)
  change(d=>{if(d.call?.id===event.id&&d.call.device===device)d.call.questions.push({text:text.trim(),reply})})
  patch({draft:'',view:'ask'})
 }
 function finish(){
  const at=Date.now()
  change(d=>finishMeeting(d,device,at));notify('Meeting recap ready')
 }
 return <>
 <div className="call-head">
 <div className="row"><div className={'live-tag grow '+(paused?'paused':'')}><i/>{paused?'Paused':'Live'} <time>{clock(seconds)}</time></div>
 <Btn kind="quiet" onClick={()=>{const at=Date.now();change(d=>pauseMeeting(d,device,at))}}>{paused?'Resume':'Pause'}</Btn>
 <Btn kind="outline" className="end-support" onClick={finish}>Finish</Btn></div>
 <h2 className="ellipsis">{event.title}</h2>
 <div className="row meta"><People ids={['alex',...event.guests]} small/><span className="ellipsis">Sample speech · Mic off</span></div>
 </div>
 <div role="group" aria-label="Meeting view" className="live-tabs">{[['transcript','Transcript'],['ask','Ask privately'],['notes','Notes']].map(([id,label])=><button key={id} aria-pressed={view===id} onClick={()=>patch({view:id})}>{label}</button>)}</div>
 {view==='notes'?<div className="scroller grow live-notes"><Field title="Private notes on this device"><textarea autoFocus rows={8} placeholder="Type a decision or action item…" value={s.localNotes[key]||''} onChange={e=>{const value=e.target.value;change(d=>{d.localNotes[key]=value})}}/></Field><small>Private notes stay out of the shared recap.</small></div>:<>
 {view==='transcript'?<Transcript rows={rows} names={pref.speakerNames}/>:<div className="scroller grow live-answers" ref={answers}>
 {!call.questions.length&&<div className="live-empty"><Orb s={34}/><h3>Ask about the discussion</h3><p>Only you see these answers.</p></div>}
 {call.questions.map(({text,reply},i)=><div key={i}><div className="ask-bubble">{text}</div><p><Orb s={20}/> {reply}</p></div>)}
 </div>}
 <div className="live-help">
 {view==='transcript'&&pref.liveHints&&<div className="live-tip"><b><Orb s={18}/> What to ask next</b><p>{liveAnswer(event,seconds,'Suggest')}</p></div>}
 <div className="row"><button onClick={()=>send('Catch me up')}>Catch me up</button><button onClick={()=>send('Next steps')}>Next steps</button></div>
 <div className="row live-compose"><input aria-label="Ask about this meeting" placeholder="Ask privately…" value={question} onChange={e=>patch({draft:e.target.value})} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing)send(question)}}/><Btn kind="send" icon="arrowUp" label="Ask about meeting" disabled={!question.trim()} onClick={()=>send(question)}/></div></div>
 </>}
 </>
}

export function LiveMeeting(){
 const {s,device}=useDesk()
 if(device!=='desk')return null
 if(!s.call)return <Ready/>
 return <Support call={s.call} key={s.call.id}/>
}
