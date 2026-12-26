import React,{useState} from 'react'
import {accounts,agentPane,canControlTask,canWrite,compatible,linkTask,profilesFor,taskGroup,uid,unlinkTask} from './model'
import {coordinatorTitle,sessionVisible} from './coordination.js'
import {fullPath,openProject,sessionTitle} from './projects'
import {useDesk,Btn,Field,I,Modal,ToolMark} from './ui'

export function ProfileChoice({host,account,value,set,master=false}){
 const {s,show,device}=useDesk()
 const profiles=profilesFor(host,account,s)
 if(!profiles.length)return device==='phone'?<p className="warning">Add an agent profile on {s.devices[host].name} to continue.</p>:<Btn kind="soft" onClick={()=>show('settings',{tab:'profiles',host})}>Add an agent profile</Btn>
 const active=profiles.find(p=>p.id===value)
 return <Field title={master?'Master agent profile':'Agent profile'}>
 <span className="row profile-field">{active&&<ToolMark name={active.tool} s={19}/>}
 <select aria-label={master?'Master agent profile':'Agent profile'} value={value||''} onChange={e=>set(e.target.value)}>
 {!active&&<option value={value||''} disabled>Choose an available profile</option>}
 {profiles.map(p=><option key={p.id} value={p.id}>{p.tool}{p.label?' · '+p.label:''}</option>)}
 </select></span></Field>
}
function Location({host,account,folder}){
 const {s}=useDesk()

 return <div className="row group-location"><I n={s.devices[host].icon}/><span>{s.devices[host].name}</span>
 <span>·</span><span>{accounts[account].name}</span><I n="folder" s={15}/>
 <span className="ellipsis" title={fullPath(host,folder)}>{folder}</span></div>
}

// All three modes share the same project, title and profile in SessionEditor.
export function RegularSession({project,target,options,sessions,chooseProject,shell,title,setTitle,chosen,setProfile,children}){
 const {s,device,go,close,change}=useDesk()
 const profile=profilesFor(target.host,target.account,s).find(p=>p.id===chosen)
 const value=title??sessionTitle({sessions},target.host,target.folder)
 const allowed=canWrite(s,target.host,device)
 const ready=!!value.trim()&&allowed&&(shell||!!profile)
 function launch(){
  if(!ready)return
  const id=uid()
  if(change(d=>openProject(d,target,{title:value,profile:shell?undefined:profile.id},device,id)))go('agents',id,{focusPrompt:id})
 }
 return <Modal className="group-start" title={project?shell?'New terminal':'New agent':'New session'} close={close} footer={<>
 <Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!ready} onClick={launch}>{shell?'Open terminal':'Start agent'}<I n="enter" s={14}/></Btn></>}>
 <div className="rows">
 {children}
 {project?<Location {...target}/>:<Field title="Project folder"><select aria-label="Project folder" value={target.key} onChange={e=>chooseProject(e.target.value)}>
 {options.map(p=><option key={p.key} value={p.key}>{s.devices[p.host].name} · {p.folder} · {accounts[p.account].name}</option>)}
 </select></Field>}
 <Field title="Title"><input data-start aria-label="Title" autoComplete="off" value={value} onFocus={e=>e.target.select()} onChange={e=>setTitle(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing){e.preventDefault();launch()}}}/></Field>
 {!shell&&<ProfileChoice host={target.host} account={target.account} value={chosen} set={setProfile}/>}
 {!allowed&&<p className="warning">This computer is offline or terminal input is off.</p>}
 </div></Modal>
}

export function MasterChoice({group,host,account,value,set}){
 const {s}=useDesk()
 const agent=agentPane(group)
 const profile=agent&&profilesFor(host,account,s).find(p=>p.id===agent.profile)
 return agent?<div className="row fixed-master"><ToolMark name={agent.type} s={20}/><span className="grow"><b>{agent.type}{profile?.label?' · '+profile.label:''}</b><small>{group.geni?'This task belongs to the Geni session. You review any messages to linked agents.':'This running agent will work on the task.'}</small></span></div>:
 <ProfileChoice master {...{host,account,value,set}}/>
}

export function LinkTask({groupId}){
 const {s,device,change,run,close,go,notify}=useDesk()
 const group=s.sessions.find(x=>x.id===groupId&&sessionVisible(s,device,x))
 const [id,pick]=useState('')
 const [title,setTitle]=useState(group?coordinatorTitle(group):'')
 const [prompt,setPrompt]=useState(group?.geni?.purpose||'')
 const [chosen,setProfile]=useState(()=>group&&profilesFor(group.host,group.account,s)[0]?.id)
 const [initial]=useState(()=>group&&[group.host,group.account,group.project,agentPane(group)?.profile,group.geni?.revision])
 if(!group||group.taskId)return <Modal title="Link task" close={close}><p>This group is already linked or unavailable. Reopen the session to check it.</p></Modal>
 const {host,account,project}=group
 if(!initial||[host,account,project,agentPane(group)?.profile,group.geni?.revision].some((value,i)=>value!==initial[i]))return <Modal title="Link task" close={close}><p>The session changed while you were reviewing it. Reopen the link to confirm its current settings.</p></Modal>
 const choices=s.tasks.filter(t=>compatible(t,group))
 const existing=choices.find(t=>t.id===id)
 const profiles=profilesFor(host,account,s)
 const profile=agentPane(group)?.profile||profiles.find(p=>p.id===chosen)?.id
 const allowed=canWrite(s,host,device)
 const ready=allowed&&profile&&(id?existing&&canControlTask(s,device,existing):title.trim())
 const instruction=existing?.prompt||existing?.title||prompt.trim()||title.trim()
 function start(){
  if(!ready)return
  const taskId=id||uid()
  const createTask=id?undefined:{id:taskId,account,host,title:title.trim(),prompt:instruction,status:'todo',time:'now'}
  change(d=>linkTask(d,device,{taskId,groupId,profile,createTask}))
  run(taskId,instruction,undefined,groupId)
  if(group.geni){
   close()
   notify('Task linked to '+coordinatorTitle(group))
   return
  }
  go('agents',groupId,{focusPrompt:groupId})
  notify('Task started in '+group.title,()=>go('tasks',taskId),'Open task')
 }
 return <Modal title="Link task" close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 <Btn kind="primary" disabled={!ready} onClick={start}>{id?'Link and start':'Create and start'}</Btn></>}>
 <div className="rows">
 <Location host={host} account={account} folder={project}/>
 {choices.length>0||id?<Field title="Task"><select aria-label="Task" value={id} onChange={e=>pick(e.target.value)}>
 {id&&!existing&&<option value={id} disabled>Task unavailable</option>}
 <option value="">Create a new task</option>{choices.map(t=><option key={t.id} value={t.id}>{t.title}</option>)}
 </select></Field>:<small>Create a task for this group. Available tasks on the same computer and account also appear here.</small>}
 {id?existing?<div className="reviewbox"><small>Instructions</small><p>{instruction}</p></div>:<p className="warning">This task is no longer available.</p>:<>
 <Field title="Task name"><input data-start aria-label="Task name" value={title} onFocus={e=>e.target.select()} onChange={e=>setTitle(e.target.value)}/></Field>
 <Field title="Instructions (optional)"><textarea aria-label="Instructions" rows={2} placeholder="What should the agent do?" value={prompt} onChange={e=>setPrompt(e.target.value)}/></Field></>}
 <MasterChoice {...{group,host,account}} value={profile} set={setProfile}/>
 {!agentPane(group)&&<small>The master agent opens in the first tab. Your existing terminals stay open.</small>}
 {!allowed&&<p className="warning">Reconnect or allow terminal input to start the task.</p>}
 </div></Modal>
}

export function UnlinkTask({groupId,taskId}){
 const {s,device,change,close,go,notify}=useDesk()
 const x=s.sessions.find(x=>x.id===groupId&&x.taskId===taskId&&sessionVisible(s,device,x))
 const t=s.tasks.find(t=>t.id===taskId&&t.agent===groupId)
 if(!x||!t||taskGroup(s,t)!==x)return <Modal title="Task link" close={close}><p>This link is no longer available.</p></Modal>
 const busy=t.status==='working'
 const stopped=t.id==='api'&&!!s.release.stopped
 const pending=t.commandReview?.state==='pending'
 if(pending)return <Modal title="Task link" close={close}><p>Review the pending command in this terminal before unlinking the task.</p></Modal>
 function detach(){
  change(d=>unlinkTask(d,device,groupId,taskId))
  close();notify('Task unlinked. All tabs are still open.')
 }
 return <Modal title="Task link" close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 {busy||stopped?<Btn kind="soft" onClick={()=>go('tasks',taskId)}>Open task</Btn>:<Btn kind="primary" onClick={detach} disabled={!canControlTask(s,device,t)}>Unlink task</Btn>}</>}>
 <div className="rows"><div className="reviewbox"><b>{t.title}</b><small>{coordinatorTitle(x)} · {agentPane(x).profile}</small></div>
 <p>{stopped?'Resume checks from this task and finish staging before unlinking.':busy?t.id==='api'?'Finish staging before unlinking.':'Finish or stop the current work in Tasks before unlinking.':x.geni?'The task stays in Tasks. Your Geni session and its linked agents stay together.':'The task and its conversation stay in Tasks. The agent stays open in this group as an independent tab.'}</p></div></Modal>
}
