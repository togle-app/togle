import React,{useState} from 'react'
import {accounts,agentPane,canWrite,compatible,hosts,linkTask,profilesFor,uid,unlinkTask,visible} from './model'
import {fullPath,openProject,projectTree,sessionTitle} from './projects'
import {useDesk,Btn,Field,I,Modal,Seg,ToolMark} from './ui'

export function ProfileChoice({host,account,value,set,master=false}){
 const {s,show}=useDesk()
 const profiles=profilesFor(host,account,s)
 if(!profiles.length)return <Btn kind="soft" onClick={()=>show('settings',{tab:'profiles',host})}>Add an agent profile</Btn>
 const active=profiles.find(p=>p.id===value)
 return <Field title={master?'Master agent profile':'Agent profile'}>
 <span className="row profile-field">{active&&<ToolMark name={active.tool} s={19}/>}
 <select aria-label={master?'Master agent profile':'Agent profile'} value={value||''} onChange={e=>set(e.target.value)}>
 {profiles.map(p=><option key={p.id} value={p.id}>{p.tool} · {p.label||p.id}</option>)}
 </select></span></Field>
}
function Location({host,account,folder}){
 return <div className="row group-location"><I n={hosts[host].icon}/><span>{hosts[host].name}</span>
 <span>·</span><span>{accounts[account].name}</span><I n="folder" s={15}/>
 <span className="ellipsis" title={fullPath(host,folder)}>{folder}</span></div>
}

export function NewSession({project,plain,host}){
 const {s,device,pins,go,close,show,change}=useDesk()
 const computers=['pc','vps'].filter(h=>visible(s,device,h))
 const options=computers.flatMap(h=>projectTree(pins,s.sessions,h))
 const [key,pick]=useState('')
 const target=project||options.find(p=>p.key===key)||options.find(p=>p.host===host)||options[0]
 const [shell,setShell]=useState(!!plain)
 const [title,setTitle]=useState(null)
 const [chosen,setProfile]=useState('')
 if(!target||!computers.includes(target.host))return <Modal title="New session" close={close}>
 <p>No shared project is available. Choose a computer and share a project first.</p>
 <Btn icon="both" kind="soft" onClick={()=>show('settings',{tab:'devices'})}>Devices</Btn></Modal>
 const profiles=profilesFor(target.host,target.account,s)
 const profile=profiles.find(p=>p.id===chosen)||profiles[0]
 const value=title??sessionTitle(s,target.host,target.folder)
 const allowed=canWrite(s,target.host,device)
 const ready=!!value.trim()&&allowed&&(shell||!!profile)
 function launch(){
  if(!ready)return
  const id=uid()
  change(d=>openProject(d,target,{title:value,profile:shell?undefined:profile.id},device,id))
  go('agents',id,{focusPrompt:id})
 }
 return <Modal className="group-start" title={project?shell?'New terminal':'New agent':'New session'} close={close} footer={<>
 <Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!ready} onClick={launch}>{shell?'Open terminal':'Start agent'}<I n="enter" s={14}/></Btn></>}>
 <div className="rows">
 {project?<Location {...target}/>:<>
 <Seg className="session-choice" label="Start with" options={[['terminal','Terminal','terminal'],['agent','Agent','bot']]} value={shell?'terminal':'agent'} set={type=>setShell(type==='terminal')}/>
 <Field title="Project folder"><select aria-label="Project folder" value={target.key} onChange={e=>{pick(e.target.value);setProfile('')}}>
 {options.map(p=><option key={p.key} value={p.key}>{hosts[p.host].name} · {p.folder} · {accounts[p.account].name}</option>)}
 </select></Field></>}
 <Field title="Title"><input data-start aria-label="Title" autoComplete="off" value={value} onFocus={e=>e.target.select()} onChange={e=>setTitle(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing){e.preventDefault();launch()}}}/></Field>
 {!shell&&<ProfileChoice host={target.host} account={target.account} value={profile?.id} set={setProfile}/>}
 {!allowed&&<p className="warning">This computer is offline or terminal input is off.</p>}
 </div></Modal>
}

export function MasterChoice({group,host,account,value,set}){
 const agent=agentPane(group)
 return agent?<div className="row fixed-master"><ToolMark name={agent.type} s={20}/><span className="grow"><b>{agent.type} · {agent.profile}</b><small>This running agent will work on the task.</small></span></div>:
 <ProfileChoice master {...{host,account,value,set}}/>
}

export function LinkTask({groupId}){
 const {s,device,change,run,close,go,notify}=useDesk()
 const group=s.sessions.find(x=>x.id===groupId&&visible(s,device,x.host))
 const [id,pick]=useState('')
 const [title,setTitle]=useState(group?.title||'')
 const [prompt,setPrompt]=useState('')
 const [chosen,setProfile]=useState('')
 if(!group||group.taskId)return <Modal title="Link task" close={close}><p>This group is already linked or unavailable. Reopen the session to check it.</p></Modal>
 const {host,account,project}=group
 const choices=s.tasks.filter(t=>compatible(t,group))
 const existing=choices.find(t=>t.id===id)
 const profiles=profilesFor(host,account,s)
 const profile=agentPane(group)?.profile||profiles.find(p=>p.id===chosen)?.id||profiles[0]?.id
 const allowed=canWrite(s,host,device)
 const ready=allowed&&profile&&(id?existing:title.trim())
 const instruction=existing?.prompt||existing?.title||prompt.trim()||title.trim()
 function start(){
  if(!ready)return
  const taskId=id||uid()
  const createTask=id?undefined:{id:taskId,account,host,title:title.trim(),prompt:instruction,status:'todo',time:'now'}
  change(d=>linkTask(d,device,{taskId,groupId,profile,createTask}))
  run(taskId,instruction,undefined,groupId)
  go('agents',groupId,{focusPrompt:groupId})
  notify('Task started in '+group.title,()=>go('tasks',taskId),'Open task')
 }
 return <Modal title="Link task" close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 <Btn kind="primary" disabled={!ready} onClick={start}>{id?'Link and start':'Create and start'}</Btn></>}>
 <div className="rows">
 <Location host={host} account={account} folder={project}/>
 {choices.length>0||id?<Field title="Task"><select aria-label="Task" value={id} onChange={e=>pick(e.target.value)}>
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
 const x=s.sessions.find(x=>x.id===groupId&&x.taskId===taskId&&visible(s,device,x.host))
 const t=s.tasks.find(t=>t.id===taskId&&t.agent===groupId)
 if(!x||!t)return <Modal title="Task link" close={close}><p>This link is no longer available.</p></Modal>
 const busy=t.status==='working'
 function detach(){
  change(d=>unlinkTask(d,device,groupId,taskId))
  close();notify('Task unlinked. All tabs are still open.')
 }
 return <Modal title="Task link" close={close} footer={<><Btn onClick={close}>Cancel</Btn>
 {busy?<Btn kind="soft" onClick={()=>go('tasks',taskId)}>Open task</Btn>:<Btn kind="primary" onClick={detach} disabled={!canWrite(s,x.host,device)}>Unlink task</Btn>}</>}>
 <div className="rows"><div className="reviewbox"><b>{t.title}</b><small>{x.title} · {agentPane(x).profile}</small></div>
 <p>{busy?'Finish or stop the current work in Tasks before unlinking.':'The task and its conversation stay in Tasks. The agent stays open in this group as an independent tab.'}</p></div></Modal>
}
