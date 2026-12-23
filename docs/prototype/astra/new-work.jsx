import React,{useState} from 'react'
import {fullPath} from './projects'
import {accounts,agentPane,canWrite,compatible,hosts,linkTask,newSession,profilesFor,uid,visible} from './model'
import {useDesk,Modal,Btn,Field,Toggle,Badge,I,Host} from './ui'
import {MasterChoice} from './groups'

export function NewWork({name,task,text,mailId,suggestion,host}){
 const {s,pins,device,change,close,go,notify,show,run}=useDesk()
 const linking=name==='linkAgent'
 const current=linking&&s.tasks.find(t=>t.id===task.id)
 const origin=mailId||suggestion?.source
 const message=s.inbox.find(m=>m.id===origin)
 const allowed=['pc','vps'].filter(h=>visible(s,device,h))
 const [target,setTarget]=useState(task?.host||(allowed.includes(host)?host:allowed[0])||'pc')
 const [account,setAccount]=useState(task?.account||suggestion?.account||message?.account||pins.find(p=>p.host===target)?.account||'work')
 const [title,setTitle]=useState(task?.title||suggestion?.title||(message?.id==='launch'?'Prepare the Storefront launch review':message?.subject||''))
 const [prompt,setPrompt]=useState(task?.prompt||'')
 const [withAgent,setWith]=useState(linking)
 const [folder,setFolder]=useState(pins.find(p=>p.host===target)?.folder||'workspace')
 const [chosen,setProfile]=useState('')
 const [groupId,setGroup]=useState('')
 const match=s.tasks.find(t=>origin&&t.link===origin||suggestion?.meeting&&suggestion.meeting===t.meeting)
 const existing=match&&visible(s,device,match.host)?match:null
 const groups=s.sessions.filter(x=>compatible(linking?current:{host:target,account},x))
 const group=groups.find(x=>x.id===groupId)
 const profiles=profilesFor(target,account,s)
 const profile=agentPane(group)?.profile||profiles.find(p=>p.id===chosen)?.id||profiles[0]?.id
 const ready=s.live[target]&&allowed.includes(target)&&(device!=='phone'||s.live.phone)
 const permitted=ready&&(!withAgent||canWrite(s,target,device))
 const stale=linking&&(!current||current.agent||['working','done'].includes(current.status))||withAgent&&groupId&&!group
 const valid=permitted&&(!origin||!!message)&&!match&&!stale&&title.trim()&&(!withAgent||profile&&(group||folder.trim()))
 function chooseDevice(host){
  setTarget(host);setGroup('');setProfile('')
  const pin=pins.find(p=>p.host===host)
  setFolder(pin?.folder||'workspace')
  if(pin&&!message&&!suggestion)setAccount(pin.account)
 }
 function confirm(){
  if(existing){go('tasks',existing.id);return}
  if(!valid)return
  const id=task?.id||uid()
  const label=title.trim()
  const instruction=text||prompt.trim()||label
  const item={id,account,host:target,title:label,prompt:prompt.trim()||(withAgent?label:'Add more detail when you’re ready.'),status:'todo',time:'now',link:origin,meeting:suggestion?.meeting}
  const sessionId=groupId||uid()
  const chosenProfile=profiles.find(p=>p.id===profile)
  change(d=>{
   if(withAgent){
    const createGroup=group?undefined:newSession(sessionId,label,target,chosenProfile.tool,account,folder.trim(),undefined,profile,d)
    if(!linkTask(d,device,{taskId:id,groupId:sessionId,createTask:linking?undefined:item,createGroup,profile}))return
    if(text)delete d.drafts[device+':task:'+id]
   }else d.tasks.unshift(item)
   if(suggestion)d.applied[suggestion.id]=id
  })
  if(withAgent)run(id,instruction,undefined,sessionId)
  if(linking&&!text)go('agents',sessionId,{focusPrompt:sessionId})
  else go('tasks',id)
  notify((withAgent?'Task started on ':'Task added on ')+hosts[target].name)
 }
 return <Modal close={close} title={linking?'Start task':'New task'} footer={<><Btn onClick={close}>Cancel</Btn>
 <Btn kind="primary" disabled={!existing&&!valid} onClick={confirm}>{existing?'Open task':linking?'Start task':withAgent?'Create and start':'Create task'}</Btn></>}>
 {existing?<div className="rows"><p>This source is already linked to a task.</p><b>{existing.title}</b><Host id={existing.host}/></div>:
 <div className="rows">
 {linking?<div className="reviewbox"><small>{hosts[target].name} · {accounts[account].name}</small><b>{title}</b>{(text||prompt)&&<p>{text||prompt}</p>}</div>:<>
 <Field title="Task name"><input data-start placeholder="What needs to be done?" value={title} onChange={e=>setTitle(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing)confirm()}}/></Field>
 <Field title="Details (optional)"><textarea rows={2} placeholder="Add instructions or a deadline" value={prompt} onChange={e=>setPrompt(e.target.value)}/></Field>
 {message&&<div className="source-line"><I n={message.kind||'mail'}/><span className="ellipsis">{message.subject}</span><Badge id={message.account} short/></div>}
 <div className="row pair">
 <Field title="Device"><select value={target} onChange={e=>chooseDevice(e.target.value)}>{allowed.map(h=><option key={h} value={h}>{hosts[h].name}{s.live[h]?'':' · Offline'}</option>)}</select></Field>
 <Field title="Account"><select value={account} onChange={e=>{setAccount(e.target.value);setGroup('');setProfile('')}} disabled={!!message||!!suggestion}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name}</option>)}</select></Field></div>
 <div className="row"><span className="grow">Start an agent now</span><Toggle label="Start an agent" on={withAgent} onChange={setWith}/></div>
 {!withAgent&&<small>This task will live on {hosts[target].name}. You can link an agent later.</small>}</>}
 {withAgent&&<>
 {!!groups.length&&<Field title="Terminal group"><select aria-label="Terminal group" value={groupId} onChange={e=>setGroup(e.target.value)}>
 <option value="">New group</option>{groups.map(x=><option key={x.id} value={x.id}>{x.title} · {x.project} · {x.tool}</option>)}</select></Field>}
 {!groupId&&<Field title="Project folder" help={fullPath(target,folder)}><input value={folder} list={'folders-'+device} onChange={e=>setFolder(e.target.value)}/><datalist id={'folders-'+device}>{pins.filter(p=>p.host===target).map(p=><option key={p.folder} value={p.folder}/>)}</datalist></Field>}
 <MasterChoice group={group} host={target} account={account} value={profile} set={setProfile}/>
 {message&&<p className="note"><I n="lock"/>Only your task instructions go to this agent. Linked messages stay in their account.</p>}</>}
 {stale?<p className="warning">This task or group is no longer available. Reopen the task to check its link.</p>:
 match?<p className="warning">Already linked to a task on a computer that isn’t shared here.</p>:origin&&!message?<p className="warning">The source agent is unavailable. Check its connection to use this message.</p>:!permitted&&<p className="warning">This device is offline or access is off. <button onClick={()=>show('settings',{tab:'devices',host:target})}>Check devices</button></p>}
 </div>}</Modal>
}
