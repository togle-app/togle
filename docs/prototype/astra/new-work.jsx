import React,{useState} from 'react'
import {accounts,hosts,newSession,uid,visible,startTask} from './model'
import {useDesk,Modal,Btn,Seg,Field,Toggle,Badge,I,Host} from './ui'
export function NewWork({name,task,text,mailId,suggestion,host,plain}){
 const {s,device,change,close,go,notify,show,run}=useDesk()
 const agentOnly=name==='newSession',linking=name==='linkAgent'
 const origin=mailId||suggestion?.source
 const message=s.mail.find(m=>m.id===origin&&s.access[m.account].mail)
 const allowed=['pc','vps'].filter(h=>visible(s,device,h))
 const [target,setTarget]=useState(task?.host||(allowed.includes(host)?host:allowed[0])||'pc')
 const [account,setAccount]=useState(task?.account||suggestion?.account||message?.account||'work')
 const [title,setTitle]=useState(task?.title||suggestion?.title||(message?.id==='launch'?'Prepare the Storefront launch review':message?.subject||''))
 const [prompt,setPrompt]=useState(task?.prompt||'')
 const [withAgent,setWith]=useState(linking||agentOnly)
 const [folder,setFolder]=useState('storefront')
 const [tool,setTool]=useState(plain?'shell':'Codex')
 const match=s.tasks.find(t=>origin&&t.link===origin||suggestion?.meeting&&suggestion.meeting===t.meeting)
 const existing=match&&visible(s,device,match.host)?match:null
 const canStart=(!origin||!!message)&&!match&&s.live[target]&&allowed.includes(target)&&(device!=='phone'||s.live.phone&&(!withAgent||s.grants[target].terminal))
 const confirm=()=>{
  if(existing){go('tasks',existing.id);return}
  const id=uid(),agent=uid(),type=tool==='shell'?hosts[target].shell:tool
  const label=title.trim()||folder.trim()+' · '+type
  if(!canStart||(!agentOnly&&!label)||withAgent&&!folder.trim())return
  change(d=>{
   if(agentOnly)d.sessions.unshift(newSession(agent,label,target,type,account,folder.trim()))
   else if(linking){
    d.sessions.unshift(newSession(agent,label,target,type,account,folder.trim(),task.id))
    d.tasks.find(t=>t.id===task.id).agent=agent
    if(text)delete d.drafts[device+':task:'+task.id]
   }else{
    const t={id,account,host:target,title:label,prompt:prompt.trim()||'Add more detail when you’re ready.',status:'todo',time:'now',agent:withAgent?agent:undefined,link:origin,meeting:suggestion?.meeting,tool:type,folder:folder.trim()}
    startTask(d,t)
    if(suggestion)d.applied[suggestion.id]=id
   }
   if(withAgent&&device==='phone')d.sessions.find(x=>x.id===agent).owner='phone'
  })
  if(agentOnly){go('agents',agent);notify('Session opened');return}
  if(linking){
   if(text){go('tasks',task.id);run(task.id,text)}
   else go('agents',agent)
   return
  }
  go('tasks',id)
  if(withAgent)run(id,prompt.trim()||label)
  notify('Task added on '+hosts[target].name)
 }
 return <Modal close={close} title={agentOnly?'New session':linking?'Add an agent':'New task'} footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!existing&&(!canStart||(!title.trim()&&!agentOnly)||withAgent&&!folder.trim())} onClick={confirm}>{existing?'Open task':agentOnly?'Open session':linking?'Start agent':withAgent?'Create and start':'Create task'}</Btn></>}>
 {existing?<div className="rows"><p>This source is already linked to a task.</p><b>{existing.title}</b><Host id={existing.host}/></div>:<div className="rows">
 {linking?<div><h3>{title}</h3><p>Open an agent on the task’s computer. You can return to this conversation anytime.</p></div>:<Field title={agentOnly?'Session name (optional)':'Task name'}><input data-start placeholder={agentOnly?'Use the project name':'What needs to be done?'} value={title} onChange={e=>setTitle(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&title.trim())confirm()}}/></Field>}
 {!agentOnly&&!linking&&<Field title="Details (optional)"><textarea rows={2} placeholder="Add instructions or a deadline" value={prompt} onChange={e=>setPrompt(e.target.value)}/></Field>}
 {message&&<div className="source-line"><I n="mail"/><span className="ellipsis">{message.subject}</span><Badge id={message.account} short/></div>}
 <div className="row pair">
 <Field title="Device"><select value={target} disabled={linking} onChange={e=>setTarget(e.target.value)}>{allowed.map(h=><option key={h} value={h}>{hosts[h].name}{s.live[h]?'':' · Offline'}</option>)}</select></Field>
 <Field title="Account"><select value={account} onChange={e=>setAccount(e.target.value)} disabled={linking||!!message||!!suggestion}>{Object.keys(accounts).map(k=><option key={k} value={k}>{accounts[k].name}</option>)}</select></Field></div>
 {!withAgent&&!linking&&!agentOnly&&<small>This task will live on {hosts[target].name}. You can add an agent later.</small>}
 {!linking&&!agentOnly&&<div className="row"><span className="grow">Start an agent now</span><Toggle label="Start an agent" on={withAgent} onChange={setWith}/></div>}
 {withAgent&&<><Field title={agentOnly?'Terminal or agent':'Agent'}><select value={tool} onChange={e=>setTool(e.target.value)}>{['Codex','Claude Code','Antigravity',...(agentOnly?['shell']:[])].map(name=><option key={name} value={name}>{name==='shell'?hosts[target].shell+' · Plain terminal':name}</option>)}</select></Field>
 <Field title="Project folder" help={hosts[target].path+folder}><input value={folder} onChange={e=>setFolder(e.target.value)}/></Field>
 {!agentOnly&&<p className="note"><I n="lock"/>Only your task instructions go to this agent. Linked messages stay in their account.</p>}</>}
 {match?<p className="warning">Already linked to a task on a computer that isn’t shared here.</p>:origin&&!message?<p className="warning">The email agent is unavailable. Check its connection to use this message.</p>:!canStart&&<p className="warning">This device is offline or access is off. <button onClick={()=>show('settings',{tab:'devices',host:target})}>Check devices</button></p>}
 </div>}
 </Modal>
}
