import React,{useState} from 'react'
import {useDesk,Btn,Modal} from './ui'
import {roomById,roomVisible,roomProblem,roomAsk} from './team-chat.js'
import {briefStatus} from './mcp.js'
import {taskMessageText} from './task-chat.js'
import {openProject,sessionProjects} from './projects.js'
import {uid,canWrite,profilesFor} from './model.js'

export function Question({room,item,brief,task,source,text,label}){
 const {show,device}=useDesk()
 if(!text||device!=='desk')return null
 const props=room?{roomId:room.id,version:room.version,itemId:item.id}:brief?{event:brief.id}:{taskId:task.id,source}
 return <Btn icon="lock" size={14} kind={room?'quiet':'text'} label={label||'Ask privately'} onMouseDown={e=>e.preventDefault()} onClick={e=>{
  const sel=window.getSelection(),snippet=sel?.toString().trim()
  const area=e.currentTarget.closest('.room-post,.task-message,.suggestion')
  const selected=snippet&&area?.contains(sel.anchorNode)&&area?.contains(sel.focusNode)&&text.includes(snippet)
  show('privateQuestion',{...props,quote:selected?snippet:text,title:room?'#'+room.name:brief?.title||task?.title,raw:text})
 }}>{!room&&'Ask privately'}</Btn>
}

function answer(quote,question){
 if(!question.trim())return ''
 if(/(earlier|older|staging|build|csv|export|release)/i.test(quote))return 'This excerpt alone cannot confirm that the current build passed staging. Match the report to the exact revision before promising a release.'
 if(/(call|meeting|invite|brief)/i.test(quote))return 'Confirm the decision, its owner and the deadline before the meeting ends. This excerpt cannot confirm that the work is done.'
 return 'The excerpt gives one account of the work. Ask for a dated result and who verified it before relying on it.'
}
export function PrivateQuestion({roomId,version,itemId,taskId,source,event,raw,title,quote}){
 const {s,device,change,close,notify,go}=useDesk()
 const scratch=!roomId&&!taskId&&!event
 const [rid]=useState(uid),[sharing,share]=useState(false)
 const room=roomById(s,roomId)
 const post=room?.posts.find(i=>i.id===itemId)
 const account=scratch?'personal':roomId?s.sessions.find(x=>x.id===(post?.from||post?.to))?.account:
  taskId?s.tasks.find(t=>t.id===taskId)?.account:s.events.find(e=>e.id===event)?.account
 const select=d=>account&&profilesFor('pc',account,d).find(p=>!p.needsLogin&&['Claude Code','Codex'].includes(p.tool))
 const scope=p=>p&&JSON.stringify([p.host,p.id,p.tool,p.generation,p.account])
 const [profile]=useState(()=>select(s)),[keepProject,choose]=useState(false)
 const key=JSON.stringify([roomId,version,itemId,taskId,source,event,quote,scope(profile)])
 const folders=d=>sessionProjects(d,device).folders.filter(f=>f.host==='pc'&&f.account==='personal')
 const note=s.privateNotes?.[key]||{prompt:'',answer:'',draft:''}
 function save(update){change(d=>{(d.privateNotes??={})[key]={...note,...update}})}
 const r=roomById(s,roomId)
 const valid=device==='desk'&&profile&&scope(profile)===scope(select(s))&&canWrite(s,'pc',device)&&(scratch||
  roomId&&roomVisible(s,device,r)&&r.version===version&&r.posts.some(i=>i.id===itemId&&i.text===raw)||
  taskId&&s.tasks.some(t=>t.id===taskId&&canWrite(s,t.host,device)&&taskMessageText(t,source)===raw)||
  event&&briefStatus(s,device,event).ready)
 const audience=r?.members.map(id=>s.sessions.find(x=>x.id===id)?.title).filter(Boolean).join(', ')
 const blocked=!valid||roomId&&(r.pending||roomProblem(s,device,r))
 function ask(){
  if(!valid||!note.prompt.trim())return
  save({asked:note.prompt,quote,answer:answer(quote||note.prompt,note.prompt),prompt:''})
 }
 function send(){
  if(change(d=>{
   const current=roomById(d,roomId)
   if(!current?.posts.some(i=>i.id===itemId&&i.text===raw)||!roomAsk(d,device,roomId,version,null,note.draft,Date.now(),rid))return false
   delete d.privateNotes[key]
   return true
  })){close();notify('Posted your note. The question stays private.')}
  else notify('Check members, message length and mentions. Your draft is safe.')
 }
 function copyTo(folder){
  if(!valid||!scratch)return
  const id=uid()
  if(!change(d=>{
   const target=folders(d).find(f=>f.key===folder.key)
   if(!target||scope(select(d))!==scope(profile)||d.privateNotes?.[key]?.answer!==note.answer)return false
   if(!openProject(d,target,{title:'Private follow-up',profile:profile.id,tool:profile.tool},device,id))return false
   d.drafts['desk:'+id+':root']=note.asked+'\n\n'+note.answer
   return true
  }))return notify('Review the folder and profile again. The private note is unchanged.')
  go('agents',id)
 }
 function keep(){
  if(!valid)return
  const id=uid()
  change(d=>{
   d.tasks.unshift({id,host:'pc',account:'personal',title:note.asked.slice(0,64),prompt:note.asked,answer:note.answer,status:'todo',time:'now'})
   delete d.privateNotes[key]
  })
  go('tasks',id)
 }
 if(!valid)return <Modal title="Private question" close={close}><p>The source or access changed. Return to the original message to check it. Nothing was shared.</p></Modal>
 if(keepProject)return <Modal title="Keep in a project" close={()=>choose(false)} footer={<Btn onClick={()=>choose(false)}>Back</Btn>}>
  <div className="rows"><p>Choose a Personal folder. A new {profile.tool} session opens with only this unsent draft. No command runs.</p>
   <blockquote>{note.asked}<br/>{note.answer}</blockquote>
   {folders(s).map(f=><Btn key={f.key} kind="outline" onClick={()=>copyTo(f)}>{f.folder}</Btn>)}
  </div></Modal>
 return <Modal title={sharing?'Review room note':scratch?'Quick question':'Ask privately'} close={close} className="rmp-modal" footer={sharing?<><Btn onClick={()=>share(false)}>Back</Btn><Btn kind="primary" disabled={!!blocked||!note.draft.trim()||note.draft.length>3000} onClick={send}>Post to {title}</Btn></>:<>
  {(note.asked||note.prompt)&&<Btn onClick={()=>{change(d=>{delete d.privateNotes[key]});close()}}>Discard</Btn>}
  <Btn onClick={close}>Close</Btn>
  <Btn kind="primary" disabled={!note.prompt.trim()} onClick={ask}>Ask</Btn></>}>
  <div className="rows">
   {sharing?<><b>{title} · {audience}</b><p>Everyone in this room can read the note. Only the text below will appear. No agent will start.</p>
    <textarea rows={6} aria-label="Room note" value={note.draft} onChange={e=>save({draft:e.target.value})}/>
    {note.draft.length>3000&&<small>{note.draft.length} / 3000</small>}{blocked&&<div className="warning">Wait for the room to be ready.</div>}</>:<>
    <b>{account==='work'?'Work':'Personal'} · {profile.tool} · {profile.label||profile.id}</b>
    <small>Uses this profile’s allowance. {scratch?'Temporary folder outside your projects. No connected tools. Discard or reset removes this example and its temporary files.':title+' · Only this excerpt goes into your question. No room post or new session.'}</small>
    {quote&&<blockquote>{quote}</blockquote>}
    {note.answer&&note.quote===quote&&<div className="rmp-card"><b>{note.asked}</b><p>{note.answer}</p>
     {roomId&&<Btn kind="outline" onClick={()=>{if(!note.draft)save({draft:note.answer});share(true)}}>Review sharing</Btn>}
     {scratch&&<div className="row wrap"><Btn kind="outline" onClick={keep}>Save as personal task</Btn>{!!folders(s).length&&<Btn kind="outline" onClick={()=>choose(true)}>Keep in a project</Btn>}</div>}</div>}
    <textarea rows={4} data-start aria-label="Private question" placeholder={scratch?'What should I check before a release?':'What does this tell us?'} value={note.prompt} onChange={e=>save({prompt:e.target.value})}/>
    <small>Sample answer · Drafts stay on this desktop until you discard them or reset the example.</small>
   </>}
  </div>
 </Modal>
}
