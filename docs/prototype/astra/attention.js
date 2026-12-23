import {accounts,appointments,hosts,people,states,updateTask,visible} from './model.js'
import {connectionIssues,inboxItems,inspect,roles} from './mcp.js'

// Each view projects the same requests. Reading mail and opening a terminal never resolve one.
export function releaseState(s,device){
 const task=s.tasks.find(t=>t.id==='api'&&t.link==='ship'&&visible(s,device,t.host))
 const session=task&&s.sessions.find(x=>x.id===task.agent&&x.taskId===task.id&&x.host===task.host)
 if(!session)return null
 const {passed,total,watch}=s.release
 const complete=passed===total
 const online=s.live[session.host]&&(device!=='phone'||s.live.phone)
 const ready=complete||task.status==='working'&&!task.job
 const route=inspect(s,task.account,'mail')
 const valid=watch&&visible(s,watch.device,task.host)&&(watch.device!=='phone'||s.live.phone)&&watch.version===route.version&&route.ready&&watch.session===session.id
 const watching=!!(valid&&online&&ready&&!complete)
 const summary=passed+' of '+total+' checks passed'
 const text=complete?'All '+total+' release checks passed, including the CSV export. Friday looks good pending your sign-off.':summary+'. I’ll confirm Friday after the last export check.'
 return {task,session,complete,online,ready,watching,summary,reply:'Hi Maya,\n\n'+text+'\n\nAlex'}
}
export function watchRelease(s,device){
 const check=releaseState(s,device)
 const r=inspect(s,'work','mail')
 if(!check?.online||!check.ready||check.complete||!r.ready||s.replies.ship?.length)return
 s.release.watch={session:check.session.id,version:r.version,device}
}
export function finishRelease(s){
 const check=releaseState(s,'desk')
 if(!check?.online||!check.ready||check.complete)return false
 s.release.passed=s.release.total
 s.release.watch=null
 const answer='All '+s.release.total+' release checks passed, including the CSV export. The release is ready for your review.'
 updateTask(s,check.task.id,{status:'ready',progress:null,answer})
 return true
}
export function mailGroup(s,m,device){
 if(s.handled[m.id])return 'Handled'
 if(s.snoozed[m.id])return 'Later'
 if(s.replies[m.id]?.length||m.id==='launch'&&appointments(s).some(e=>e.source===m.id&&e.invited))return 'Waiting on others'
 if(m.id==='ship'&&releaseState(s,device)?.watching)return 'Geni is watching'
 return m.priority?'Your turn':'Worth knowing'
}
export function attention(s,device){
 const entries=[]
 const tasks=s.tasks.filter(t=>visible(s,device,t.host))
 const inbox=inboxItems(s)
 const mail=inbox.filter(m=>mailGroup(s,m,device)==='Your turn')
 const taskRow=t=>({key:'task-'+t.id,task:t,title:t.title,detail:[hosts[t.host].name,accounts[t.account].name,s.live[t.host]?states[t.status]:'Offline'].join(' · ')})
 for(const t of tasks)if(t.status==='waiting')entries.push(taskRow(t))
 for(const route of connectionIssues(s)){
  const {account,host,kinds,kind,name}=route
  const group=kinds.length>1
  entries.push({key:account+kind,route,title:accounts[account].name+' '+(group?'agent is offline':roles[kind]+' needs attention'),
   detail:[name,hosts[host].name,...(group?kinds.map(k=>roles[k]):[])].join(' · ')})
 }
 for(const m of mail){
  const check=m.id==='ship'&&releaseState(s,device)
  entries.push({key:'mail-'+m.id,mail:m,title:m.subject,detail:people[m.who].name+' · '+(m.channel?m.channel+' · ':'')+accounts[m.account].name+(check?.complete?' · Checks passed':m.id==='ship'?' · By 3 PM':'')})
 }
 for(const t of tasks){
  // The release check is evidence for Maya’s decision. Keep the full result in Tasks.
  if(t.status!=='ready'||t.id==='api'&&s.release.passed===s.release.total&&inbox.some(m=>m.taskId===t.id))continue
  entries.push(taskRow(t))
 }
 return entries
}
export function dependencies(s,host,device){
 const sessions=s.sessions.filter(x=>x.host===host&&visible(s,device,host))
 const active=sessions.filter(x=>s.tasks.some(t=>t.agent===x.id&&['working','waiting'].includes(t.status)))
 const feeds=[]
 for(const [account,bindings] of Object.entries(s.bindings)){
  for(const [kind,r] of Object.entries(bindings))if(r.host===host)feeds.push({account,kind,label:accounts[account].name+' '+roles[kind]})
 }
 const routines=s.routines.filter(r=>r.active&&(r.host===host&&visible(s,device,host)||!r.host&&feeds.some(f=>f.account===r.account&&['mail','cal'].includes(f.kind))))
 return {sessions,active,feeds,routines}
}
