import React,{useState} from 'react'
import {meetingCheck} from './attention'
import {accounts,people,states,visible} from './model'
import {useDesk,Modal,Btn,I,Badge} from './ui'
import {prepareBrief,threadRef,validThread} from './mcp'

function options(s,e,device){
 if(device!=='desk')return []
 const messages=s.mail.filter(m=>m.account===e.account&&s.access[m.account].mail)
 const tasks=s.tasks.filter(t=>t.account===e.account&&visible(s,device,t.host))
 return [
  ...messages.map(m=>({key:'mail-'+m.id,id:m.id,page:'inbox',icon:'mail',title:m.subject,from:people[m.who].name,text:m.summary})),
  ...tasks.map(t=>({key:'task-'+t.id,id:t.id,page:'tasks',icon:'tasks',title:t.title,from:s.devices[t.host].name+' · '+states[t.status],text:t.log?.filter(l=>l.by==='agent').at(-1)?.text||t.answer||t.prompt}))
 ]
}
export function selectedSources(s,e,device){
 const selected=s.sources[e.id]||['mail-'+e.source]
 return options(s,e,device).filter(o=>selected.includes(o.key)).map(o=>o.key==='task-api'?{...o,text:meetingCheck(s,device)}:o)
}

export function Sources({event}){
 const {s,device,change,notify,close}=useDesk()
 const items=options(s,event,device)
 const [selection,set]=useState(()=>selectedSources(s,event,device).map(i=>i.key))
 const [review]=useState(()=>threadRef(s,'meetings',event.id))
 const enabled=device==='desk'&&validThread(s,device,review)&&s.events.some(e=>e.id===event.id&&e.account===event.account&&e.title===event.title&&e.day===event.day&&e.at===event.at)
 const save=()=>{
  if(!enabled)return
  change(d=>{
   if(!validThread(d,device,review))return
   const hidden=(d.sources[event.id]||[]).filter(key=>!items.some(item=>item.key===key))
   d.sources[event.id]=[...hidden,...items.filter(i=>selection.includes(i.key)).map(i=>i.key)]
   prepareBrief(d,device,event.id)
  });close();notify('Meeting brief updated')
 }
 return <Modal title="Sources for this meeting" close={close} footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!enabled} onClick={save}>Update brief</Btn></>}>
 {enabled?<div className="rows">
 <Badge id={event.account}/>
 <div><h3>{event.title}</h3><p>The invitation is always included. Choose any extra context for your private brief.</p></div>
 {['inbox','tasks'].map(page=>{
  const group=items.filter(i=>i.page===page)
  if(!group.length)return null
  return <div key={page} className="source-group"><b>{page==='inbox'?'Email':'Tasks'}</b>
   {group.map(i=><label key={i.key} className="source-option"><input type="checkbox" checked={selection.includes(i.key)} onChange={()=>set(prev=>prev.includes(i.key)?prev.filter(v=>v!==i.key):[...prev,i.key])}/>
   <span className="grow"><b>{i.title}</b><small>{i.from}</small>{selection.includes(i.key)&&<p>{i.text}</p>}</span></label>)}
  </div>
 })}
 <p className="note"><I n="shield"/>Sources stay on this computer. Review the new brief before sharing it with your phone. Guests receive nothing.</p>
 </div>:<p className="warning">{device==='phone'?'Choose private sources on the calendar computer.':'The event or its calendar connection changed. Reopen it to review the sources.'}</p>}
 </Modal>
}

export function SourceLinks({extra}){
 const {go}=useDesk()
 return <div className="row wrap source-links">
 {extra.map(i=><Btn kind="text" icon={i.icon} key={i.key} onClick={()=>go(i.page,i.id)}>{i.title}<I n="arrowNE" s={13}/></Btn>)}
 </div>
}
