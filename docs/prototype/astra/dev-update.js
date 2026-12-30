// Offline design example. These are reports from a simulated Windows
// launcher, never commands to the operating system or the native updater.
import {restoreChecks} from './work-evidence.js'
import {sessionStatus} from './session-state.js'
import {closeForUpdate} from './session-recovery.js'
const current='1.4',target='1.5'
export function updateImpact(s){
 if(s.viewer==='phone')return null
 const local=s.sessions.filter(x=>x.host==='pc'&&!x.archived&&!x.closed)
 const active=local.filter(x=>sessionStatus(s,'desk',x)==='working'||x.tabs.some(p=>p.port)||
  s.talkLog?.some(q=>q.to===x.id&&q.state==='running'))
 const running=active.map(x=>x.title)
 const waiting=local.filter(x=>sessionStatus(s,'desk',x)==='waiting'&&!active.includes(x)).map(x=>x.title)
 const inputs=Object.entries(s.drafts).filter(([key,text])=>text?.trim()&&!key.startsWith('phone:'))
 const drafts=inputs.map(([key])=>local.find(x=>key.startsWith('desk:'+x.id+':'))?.title||
   s.tasks.find(t=>key==='desk:task:'+t.id)?.title||s.inbox?.find(m=>m.id===key)?.subject||
   (key.startsWith('desk:room:')?'Team':'Unsent message'))
 for(const [key,d] of Object.entries(s.composeDrafts||{}))if(key.startsWith('desk:')&&(d.to||d.subject||d.text))drafts.push('New email')
 if(s.scriptDraft?.input&&!s.scriptDraft.receipt?.id)drafts.push('Local script')
 return {sessions:local.length,running,waiting,drafts}
}
export function devState(s){
 return s.devUpdate||{version:0,phase:'available',desktop:current,host:current,goal:target,stops:0}
}
export function beginDevUpdate(s,device,version,scenario='success',now=Date.now()){
 const state=devState(s)
 if(device!=='desk'||s.viewer==='phone'||version!==state.version||!s.prefs.desk.checked||
  !['success','invalid','rollback','inside','mixed','locked','transient'].includes(scenario)||
  ['checking','switching','current'].includes(state.phase))return false
 s.devUpdate={...state,version:version+1,phase:'checking',scenario,retries:0,due:now+650}
 return true
}
export function advanceDevUpdate(s,now=Date.now()){
 const d=s.devUpdate
 if(!d||!Number.isFinite(d.due)||now<d.due)return
 delete d.due
 if(d.phase==='checking'){
  if(['locked','transient'].includes(d.scenario)&&!d.retries){
   d.retries=1
   d.due=now+850
   return
  }
  if(d.scenario==='locked'){d.phase='blocked';return}
  if(d.scenario==='inside'){d.phase='external';return}
  if(d.scenario==='invalid'){d.phase='failed';return}
  if(d.scenario==='mixed'){d.desktop=d.goal;d.phase='mixed';return}
  d.phase='switching'
  restoreChecks(s)
  d.stops++
  // The launcher can terminate the process before a final CLI snapshot.
  // Keep the host's earlier record and mailbox, including first launches.
  for(const x of s.sessions)closeForUpdate(s,x)
  for(const q of s.talkLog||[]){
   if(!s.sessions.some(x=>x.id===q.to&&x.host==='pc'&&x.closed))continue
   if(q.state==='running'||q.checked&&['queued','offline'].includes(q.state)){
    q.state='check'
    delete q.due
   }
  }
  d.due=now+700
  return
 }
 if(d.phase!=='switching')return
 d.desktop=d.host=d.scenario==='rollback'?current:d.goal
 d.phase=d.desktop===d.goal&&d.host===d.goal?'current':'restored'
}
