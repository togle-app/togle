import {requestText,sourceId} from './work-evidence.js'
import React,{useState} from 'react'
import {fullPath} from './projects'
import {computers,accounts,agentPane,canControlTask,compatible,linkTask,newSession,profilesFor,uid,visible} from './model'
import {useDesk,Modal,Btn,Field,Toggle,Badge,I,Host} from './ui'
import {sessionVisible} from './session-state.js'
import {addChecklistTask,canReadRecap} from './goals.js'
import {inspect,kindOf,serviceAllowed} from './mcp.js'
import {MasterChoice} from './groups'
import {grantProof} from './access.js'
import {isTimedRequest} from './time-request.js'
import {scheduleFromText,scheduleIntent} from './scheduled-job.js'

export function NewWork({name,task,text,mailId,suggestion,host,localTaskId,initialTitle,initialAccount,draftKey,onSaved}){
 const {s,locations,device,change,close,go,notify,show,run}=useDesk()
 const linking=name==='linkAgent'
 const current=linking&&s.tasks.find(t=>t.id===task.id)
 const copying=!!localTaskId
 const local=copying&&device==='phone'&&s.tasks.find(t=>t.id===localTaskId&&t.host==='phone')
 const [original]=useState(()=>local&&{...local})
 const origin=mailId||suggestion?.source
 const message=s.inbox.find(m=>m.id===origin)
 const meeting=suggestion?.meeting
 const event=meeting&&(s.events.find(e=>e.id===meeting)||s.recaps[meeting]?.event)
 const [source]=useState(()=>message||event)
 const [approvedSource]=useState(()=>grantProof(s,device,s.bindings[source?.account]?.[origin?kindOf(source||{}):'cal']?.host,origin?'inbox':'calendar'))
 const [approval]=useState(()=>Object.fromEntries(computers(s).map(h=>[h,grantProof(s,device,h)])))
 function sourceReady(state){
  if(!origin&&!suggestion?.meeting)return true
  if(!source||source.account!==account||source.id!==(origin||suggestion.meeting))return false
  if(!origin&&source.adhoc)return canReadRecap(state,device,meeting)&&state.recaps[meeting].event.adhoc&&
   state.recaps[meeting].event.account===account&&state.recaps[meeting].action===suggestion.title
  const kind=origin?kindOf(source):'cal'
  const route=inspect(state,account,kind)
  return route.ready&&route.version===source.routeVersion&&grantProof(state,device,route.host,origin?'inbox':'calendar')===approvedSource&&
   serviceAllowed(state,device,route.host,origin?'inboxChat':'calendar')&&
   state.data[route.tool.source]?.some(row=>row.id===source.id&&row.account===account&&(!origin||requestText(row)===requestText(source)))
 }
 const allowed=computers(s).filter(h=>visible(s,device,h))
 if(device==='phone'&&!linking&&!copying&&!origin&&!suggestion)allowed.push('phone')
 const sourceHost=message?.id==='bug-218'&&device==='desk'?'pc':source&&s.bindings[source.account]?.[origin?kindOf(source):'cal']?.host
 const [target,setTarget]=useState(task?.host||sourceHost||host||allowed.find(h=>canControlTask(s,device,{host:h}))||allowed[0]||'pc')
 const privateTask=target==='phone'
 const [account,setAccount]=useState(privateTask?'personal':original?.account||task?.account||suggestion?.account||message?.account||initialAccount||locations.find(p=>p.host===target)?.account||'work')
 const [title,setTitle]=useState(original?.title||task?.title||suggestion?.title||initialTitle||(message?.id==='launch'?'Prepare the Storefront launch review':message?.subject||''))
 const [prompt,setPrompt]=useState(original?.prompt||task?.prompt||(message?.id==='bug-218'?requestText(message):''))
 const [startNow,setWith]=useState(linking)
 const defaultFolder=(host,account)=>locations.find(p=>p.host===host&&p.account===account)?.folder||'workspace'
 const [folder,setFolder]=useState(()=>defaultFolder(target,account))
 const [chosen,setProfile]=useState('')
 const [groupId,setGroup]=useState('')
 const [error,setError]=useState('')
 const simple=!linking&&!copying&&!origin&&!suggestion
 const timed=simple&&!privateTask&&isTimedRequest(title)
 const withAgent=startNow&&!timed
 const destination=timed?scheduleIntent(s,device,title,target).host:target
 const match=s.tasks.find(t=>origin&&t.link===origin||suggestion&&(suggestion.meeting&&suggestion.meeting===t.meeting||s.applied[suggestion.id]===t.id)||local?.copyId===t.id)
 const existing=match&&visible(s,device,match.host)?match:null
 const groups=s.sessions.filter(x=>sessionVisible(s,device,x)&&compatible(linking?current:{host:target,account},x))
 const group=groups.find(x=>x.id===groupId)
 const profiles=profilesFor(target,account,s)
 const profile=agentPane(group)?.profile||(chosen?profiles.find(p=>p.id===chosen)?.id:profiles[0]?.id)
 const permitted=allowed.includes(target)&&canControlTask(s,device,{host:target})
 const stale=linking&&(!current||current.agent||current.host!==target||current.account!==account||current.title!==title||current.prompt!==task.prompt||['working','done'].includes(current.status))||
  withAgent&&groupId&&!group||suggestion&&s.applied[suggestion.id]||copying&&(!local||local.copyId||local.title!==original?.title||local.prompt!==original?.prompt||local.status!==original?.status)
 const approvedTarget=state=>privateTask||approval[target]===grantProof(state,device,target)
 if((origin||meeting)&&!sourceReady(s)||linking&&(!visible(s,device,target)||!approvedTarget(s))){
  return <Modal title="Task source unavailable" close={close} footer={<Btn kind="soft" onClick={close}>Close</Btn>}>
   <p role="alert">The source, computer or your access changed. Return to the original item to review a new task.</p>
  </Modal>
 }
 const valid=permitted&&approvedTarget(s)&&sourceReady(s)&&!match&&!stale&&title.trim()&&(!withAgent||!privateTask&&!copying&&profile&&(group||folder.trim()))
 function chooseDevice(host){
  setTarget(host);setGroup('');setProfile('')
  setFolder(defaultFolder(host,account))
  if(host==='phone'){setAccount('personal');setWith(false)}
 }
 function confirm(){
  if(existing){go('tasks',existing.id);return}
  if(!valid)return
  if(timed){
   const result=change(d=>{
    const owner=scheduleIntent(d,device,title,target).host
    if(owner&&approval[owner]!==grantProof(d,device,owner))return false
    const scheduled=scheduleFromText(d,device,title,{locations,host:target,account,details:prompt})
    if(draftKey&&scheduled.jobId)delete d.drafts[draftKey]
    return scheduled
   })
   if(!result||result.error){setError(result?.error||'Your access changed. Open the task again.');return}
   onSaved?.()
   go('tasks',null,{taskTab:'scheduled',host:'all',routineId:result.jobId,detail:true,taskQuery:''})
   notify('Scheduled with Geni')
   return
  }
  const id=task?.id||uid()
  const label=title.trim()
  const instruction=text||prompt.trim()||label
  const item={id,account,host:target,title:label,prompt:prompt.trim()||(withAgent?label:''),status:'todo',time:'now',link:origin,meeting:suggestion?.meeting,...message?.id==='bug-218'?{requestKey:sourceId(message)}:{}}
  const sessionId=groupId||uid()
  const chosenProfile=profiles.find(p=>p.id===profile)
  const saved=change(d=>{
   if(!approvedTarget(d)||!sourceReady(d)||suggestion&&d.applied[suggestion.id]||origin&&d.tasks.some(t=>t.link===origin)||suggestion?.meeting&&d.tasks.some(t=>t.meeting===suggestion.meeting))return
   if(withAgent){
    if(privateTask||copying||!group&&!chosenProfile)return
    const createGroup=group?undefined:newSession(sessionId,label,target,chosenProfile.tool,account,folder.trim(),undefined,profile,d)
    if(!group&&!createGroup)return
    if(!linkTask(d,device,{taskId:id,groupId:sessionId,createTask:linking?undefined:item,createGroup,profile}))return
    if(text)delete d.drafts[device+':task:'+id]
   }else if(!addChecklistTask(d,device,item,original))return
   if(suggestion)d.applied[suggestion.id]=id
   if(draftKey)delete d.drafts[draftKey]
   return true
  })
  if(!saved){notify('Task changed. Review the latest version before continuing.');return}
  onSaved?.()
  if(withAgent)run(id,instruction,undefined,sessionId)
  if(linking&&!text)go('agents',sessionId,{focusPrompt:sessionId})
  else go('tasks',id)
  notify(privateTask?'Saved on this phone':(copying?'Copied to ':withAgent?'Task started on ':'Task added on ')+s.devices[target].name)
 }
 return <Modal close={close} title={copying?'Send to computer':linking?'Start task':'New task'} footer={<><Btn onClick={close}>Cancel</Btn>
 <Btn kind="primary" disabled={!existing&&!valid} onClick={confirm}>{existing?'Open task':copying?'Copy task':linking?'Start task':timed?'Schedule':withAgent?'Create and start':'Create task'}</Btn></>}>
 {existing?<div className="rows"><p>This source is already linked to a task.</p><b>{existing.title}</b><Host id={existing.host}/></div>:
 <div className="rows">
 {!approvedTarget(s)&&<p role="alert" className="warning">Access changed on the selected computer. Close this form and review the task again.</p>}
 {linking?<div className="reviewbox"><small>{s.devices[target].name} · {accounts[account].name}</small><b>{title}</b>{(text||prompt)&&<p>{text||prompt}</p>}</div>:<>
 <Field title="Task name"><input data-start placeholder={simple&&!privateTask?'Try “Review builds every weekday at 9 AM”':'What needs to be done?'} value={title} onChange={e=>{setTitle(e.target.value);setError('');if(simple&&isTimedRequest(e.target.value))setWith(false)}} onKeyDown={e=>{if(!copying&&e.key==='Enter'&&!e.nativeEvent.isComposing)confirm()}}/></Field>
 {error&&<p role="alert" className="warning">{error}</p>}
 {message&&<div className="source-line"><I n={message.kind||'mail'}/><span className="ellipsis">{message.subject}</span><Badge id={message.account} short/></div>}
 {!copying&&!privateTask&&<small>{timed?'Scheduled run · ':''}{accounts[account].name} · {s.devices[destination]?.name||'Check computer name'}</small>}
 <details className="task-options-toggle" open={copying||privateTask||!permitted}>
 <summary>{simple?'Details':'Task details'}</summary>
 <div className="rows">
 <Field title="Details (optional)"><textarea rows={2} placeholder="Add instructions or a deadline" value={prompt} onChange={e=>setPrompt(e.target.value)}/></Field>
 <div className="row pair">
 <Field title="Device"><select value={target} onChange={e=>chooseDevice(e.target.value)}>{!allowed.includes(target)&&<option value={target} disabled>Unavailable</option>}{allowed.map(h=><option key={h} value={h}>{h==='phone'?'This phone only':s.devices[h].name}{s.live[h]?'':' · Offline'}</option>)}</select></Field>
 <Field title="Account"><select value={account} onChange={e=>{setAccount(e.target.value);setFolder(defaultFolder(target,e.target.value));setGroup('');setProfile('')}} disabled={privateTask||!!message||!!suggestion}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name}</option>)}</select></Field></div>
 {privateTask?<p className="note"><I n="lock"/>Private checklist on this phone. To use an agent, review a copy for a computer later.</p>:
  copying?<p className="note"><I n="lock"/>Only this name and these details will go to {s.devices[target].name} · {accounts[account].name}. The original stays private and no agent starts.</p>:<>
  {!timed&&<div className="row"><span className="grow">Start an agent now</span><Toggle label="Start an agent" on={withAgent} onChange={setWith}/></div>}</>}
 </div></details></>}
 {withAgent&&<>
 <details className="task-options-toggle" open={!profile||!group&&!folder.trim()}>
 <summary>{group?group.title:'New session · '+(folder.trim()||'Choose folder')}</summary>
 <div className="rows">
 {!!groups.length&&<Field title="Terminal group"><select aria-label="Terminal group" value={groupId} onChange={e=>setGroup(e.target.value)}>
 <option value="">New group</option>{groups.map(x=><option key={x.id} value={x.id}>{x.title} · {x.project} · {x.tool}</option>)}</select></Field>}
 {!groupId&&<Field title="Project folder" help={fullPath(target,folder)}><input value={folder} list={'folders-'+device} onChange={e=>setFolder(e.target.value)}/><datalist id={'folders-'+device}>{locations.filter(p=>p.host===target&&p.account===account).map(p=><option key={p.folder} value={p.folder}/>)}</datalist></Field>}
 <MasterChoice group={group} host={target} account={account} value={profile} set={setProfile}/>
 </div></details>
 {!profile&&<p role="alert">Choose an available profile for this account before starting.</p>}
 {message&&<p className="note"><I n="lock"/>Only your task instructions go to this agent. Linked messages stay in their account.</p>}</>}
 {stale?<p className="warning">This task or group is no longer available. Reopen the task to check its link.</p>:
 match?<p className="warning">Already linked to a task on a computer that isn’t shared here.</p>:!sourceReady(s)?<p className="warning">The source changed or is unavailable. Reopen it to review the task.</p>:!permitted&&<p className="warning">This device is offline or access is off. <button onClick={()=>show('settings',{tab:'devices',host:target})}>Check devices</button></p>}
 </div>}</Modal>
}
