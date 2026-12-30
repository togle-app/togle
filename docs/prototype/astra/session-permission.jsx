import React,{useEffect,useLayoutEffect,useRef,useState} from 'react'
import {agentPane,accounts,taskGroup,uid} from './model.js'
import {commandOffer,sessionById} from './session-state.js'
import {fullPath} from './projects.js'
import {Btn,I,Modal,ToolMark,useDesk} from './ui'
import {beginSessionPermission,cancelSessionPermission,currentSessionPermission,disableSessionPermission,enableSessionPermission,leavePermissionWindow,pairedTerminal,sessionPermissionProblem,sessionPermissionReview} from './session-permission.js'

export function SessionPermissionSwitch({x}){
 const {s,device,change,show,notify}=useDesk()
 const [windowId]=useState(uid)
 const el=useRef(null)
 const enabled=!!x.yolo?.enabled
 const problem=sessionPermissionProblem(s,device,x,windowId)
 const holding=useRef(false)
 holding.current=x.yoloReviews?.[device]?.windowId===windowId||
  enabled&&x.yolo.windowId===windowId&&pairedTerminal(device,x.host)
 // A different tab, workspace overlay or hidden device can keep React mounted
 // while its terminal has disappeared. A paired permission ends with the view.
 useLayoutEffect(()=>{
  const node=el.current
  const release=()=>{
   if(!holding.current)return
   holding.current=false
   change(d=>leavePermissionWindow(d,device,x.id,windowId))
  }
  const check=()=>{if(!node.offsetWidth||document.hidden)release()}
  const observer=new ResizeObserver(check)
  observer.observe(node)
  document.addEventListener('visibilitychange',check)
  return ()=>{observer.disconnect();document.removeEventListener('visibilitychange',check);release()}
 },[device,x.id,windowId,change])
 function open(){
  if(!el.current?.offsetWidth||document.hidden)return
  if(problem){show('sessionPermission',{sessionId:x.id,windowId});return}
  if(enabled){
   if(!change(d=>disableSessionPermission(d,device,x.id,windowId,x.yolo.version)))notify('The session changed. Check the current YOLO setting.')
   return
  }
  const review=sessionPermissionReview(s,device,x.id,windowId)
  if(!review||!change(d=>beginSessionPermission(d,device,review))){notify('Check your access and reopen this session.');return}
  show('sessionPermission',{review})
 }
 return <button ref={el} className={'session-permission'+(enabled?' enabled':'')} type="button" aria-pressed={enabled}
  title={problem||(enabled?'Turn off YOLO in this session':'Review automatic approvals for this session')}
  disabled={!!problem&&device==='desk'} onClick={open}>YOLO {enabled?'on':'off'}</button>
}

export function SessionPermission({review,sessionId,windowId}){
 const {s,device,change,close,notify}=useDesk()
 const x=review?currentSessionPermission(s,device,review):sessionById(s,sessionId)
 const problem=!review&&sessionPermissionProblem(s,device,x,windowId)
 useEffect(()=>{
  if(review&&!x){close();notify('Session or access changed. The old YOLO review closed.')}
 },[review,x,close,notify])
 useEffect(()=>()=>{
  if(review)change(d=>cancelSessionPermission(d,device,review))
 },[review,device,change])
 if(!review)return <Modal title="YOLO mode" close={close} footer={<Btn kind="soft" onClick={close}>Done</Btn>}>
  <p>{problem||'Access changed. Reopen YOLO from the current session.'}</p>
 </Modal>
 if(!x)return null
 const agent=agentPane(x)
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const offer=task?.commandReview?.state==='pending'&&commandOffer(s,device,task.id)
 function confirm(){
  const accepted=change(d=>enableSessionPermission(d,device,review))
  close()
  if(!accepted)notify('Session or access changed. Review YOLO again.')
 }
 return <Modal title="Enable YOLO for this session?" close={close} className="permission-dialog"
  footer={<><Btn data-start onClick={close}>Cancel</Btn><Btn kind="danger" onClick={confirm}>Enable YOLO</Btn></>}>
  <div className="rows">
   <div className="reviewbox">
    <small>{s.devices[x.host].name} · {accounts[x.account].name}</small>
    <b>{review.label}</b>
    <span className="inline"><ToolMark name={agent.type}/>{agent.type} · {review.profile}</span>
    <small>{fullPath(x.host,x.project)}</small>
   </div>
   <div className="permission-warning">
    <div className="row"><I n="shield" s={17}/><b>Automatic approvals</b></div>
    <p>Togle will approve eligible {agent.type==='Claude Code'?'commands, file access and Claude Code connector calls':'commands and file access'} in this session, including requests already waiting. This can change files without asking again.</p>
   </div>
   {offer?<div className="reviewbox"><b>Pending command included</b><code>{offer.command}</code>
    <small>Shows changes to the release notes. The preview records an approval only.</small></div>:
    task?.commandReview?.state==='pending'&&<p className="warning">The pending request still needs a decision on {s.devices[x.host].name}.</p>}
   {s.rooms?.some(r=>r.members.includes(x.id))&&<small>Applies to this session in {s.rooms.filter(r=>r.members.includes(x.id)).map(r=>'#'+r.name).join(', ')}.</small>}
   <p>Agents that {x.title} assigns work to use this setting for that task. A discussion can’t authorize an edit. Sign-ins and folder trust still need you.</p>
   <small>{pairedTerminal(device,x.host)?'YOLO ends when you leave this terminal or lose access.':'YOLO stays on for this session until you switch it off or the agent stops.'} Choose YOLO on to turn it off. No commands run in this preview.</small>
  </div>
 </Modal>
}
