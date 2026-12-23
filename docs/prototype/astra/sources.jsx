import React,{useState} from 'react'
import {accounts,hosts,people,states,visible} from './model'
import {useDesk,Modal,Btn,I,Badge} from './ui'

function options(s,e,device){
 const messages=s.mail.filter(m=>m.account===e.account&&s.access[m.account].mail)
 const tasks=s.tasks.filter(t=>t.account===e.account&&visible(s,device,t.host))
 return [
  ...messages.map(m=>({key:'mail-'+m.id,id:m.id,page:'inbox',icon:'mail',title:m.subject,from:people[m.who].name,text:m.summary})),
  ...tasks.map(t=>({key:'task-'+t.id,id:t.id,page:'tasks',icon:'tasks',title:t.title,from:hosts[t.host].name+' · '+states[t.status],text:t.log?.filter(l=>l.by==='agent').at(-1)?.text||t.answer||t.prompt}))
 ]
}
export function selectedSources(s,e,device){
 const selected=s.sources[e.id]||['mail-'+e.source]
 return options(s,e,device).filter(o=>selected.includes(o.key))
}

export function Sources({event}){
 const {s,device,change,notify,close}=useDesk()
 const items=options(s,event,device)
 const [selection,set]=useState(()=>selectedSources(s,event,device).map(i=>i.key))
 const enabled=s.access[event.account].cal
 const save=()=>{
  if(!enabled)return
  change(d=>{
   const hidden=(d.sources[event.id]||[]).filter(key=>!items.some(item=>item.key===key))
   d.sources[event.id]=[...hidden,...items.filter(i=>selection.includes(i.key)).map(i=>i.key)]
   d.briefs[event.id]=true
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
 <p className="note"><I n="shield"/>Your paired devices see the same selections where access is allowed. Guests receive nothing. Private notes stay on this device.</p>
 </div>:<p className="warning">The calendar agent is unavailable.</p>}
 </Modal>
}

export function SourceLinks({extra}){
 const {go}=useDesk()
 return <div className="row wrap source-links">
 {extra.map(i=><Btn kind="text" icon={i.icon} key={i.key} onClick={()=>go(i.page,i.id)}>{i.title}<I n="arrowNE" s={13}/></Btn>)}
 </div>
}
