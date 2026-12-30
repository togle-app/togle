// A Togle session exists before a provider writes its first conversation.
// The example models verified host records. Missing history on its own is
// never proof of a first launch, and a title is never an address.
import {agentPane,canWrite,profilesFor} from './model.js'

const accountFor=(s,x)=>profilesFor(x.host,x.account,s).find(p=>
 p.id===agentPane(x)?.profile&&p.tool===agentPane(x)?.type)
function binding(s,x){
 const pane=agentPane(x),profile=accountFor(s,x)
 return JSON.stringify([x.id,x.host,s.devices[x.host]?.pairRevision,x.account,x.project,
  pane?.id,pane?.type,pane?.cwd,pane?.profile,profile?.generation,x.conversation,x.restart])
}
export function closeForUpdate(s,x){
 if(x.host!=='pc'||x.archived||x.closed||!agentPane(x))return false
 x.closed=true
 x.restart=(x.restart||0)+1
 x.savedBinding=accountFor(s,x)?binding(s,x):null
 return true
}
export function restoreOffer(s,device,x){
 if(!x?.archived||!x.closed||x.host!=='pc'||device!=='desk'||s.viewer==='phone'||!agentPane(x))return null
 if(!canWrite(s,x.host,device)||s.devUpdate?.phase==='switching')return null
 return JSON.stringify([binding(s,x),x.restoreRevision||0])
}
export function restoreSavedSession(s,device,id,source){
 const x=s.sessions.find(row=>row.id===id)
 if(!source||restoreOffer(s,device,x)!==source)return false
 // Returning to the list never launches the CLI or restores old mail.
 delete x.archived
 x.restoreRevision=(x.restoreRevision||0)+1
 return true
}
// The host supplies a verification result. An entry found in the CLI history
// may describe the exact conversation of an existing task. Its index cannot
// act as a second launcher, including from a previously opened Earlier list.
export const historyOwner=(s,id)=>id&&s.sessions.find(x=>x.historyCopy===id||x.recovery?.copy===id)
function recoveryProblem(s,x){
 const r=x.recovery
 if(!r)return ''
 if(r.state==='ambiguous')return 'Two saved conversations match this task. Read the history to check which one you need.'
 if(r.state==='in-use')return 'This conversation is open in another terminal. Close it there first.'
 if(r.state==='interrupted')return 'Togle closed before it could confirm the first message. Check the history before sending it again.'
 if(r.state==='independent')return 'The other session has work of its own. Both histories are saved separately.'
 if(r.state!=='verified'||!r.thread||!r.version||r.session!==x.id||r.taskId!==x.taskId||
  !s.tasks.some(t=>t.agent===x.id&&t.id===x.taskId&&t.host===x.host&&t.account===x.account)||
  s.sessions.some(y=>y!==x&&(y.id===r.copy||y.thread===r.thread||y.recovery?.thread===r.thread)))
  return 'Togle couldn’t verify this task’s original conversation. Check its history and the original profile.'
 return ''
}
export function resumeOffer(s,device,x){
 if(!x?.closed||x.archived||!agentPane(x))return null
 const pending=(s.talkLog||[]).filter(q=>q.to===x.id&&['queued','offline'].includes(q.state)&&!q.checked)
 const first=x.conversation==='first'
 const entry={first,count:pending.length,source:null}
 const unavailable=problem=>({...entry,problem})
 if(!s.devices[x.host])return unavailable('Reconnect the original computer to continue.')
 if(device!=='desk'||s.viewer==='phone')return unavailable('Continue on '+s.devices[x.host].name+'.')
 if(s.devUpdate?.phase==='switching'&&x.host==='pc')return unavailable('Waiting for Togle to reopen.')
 if(!s.live[x.host])return unavailable('Reconnect '+s.devices[x.host].name+' to continue.')
 if(!canWrite(s,x.host,device)||x.frozen)return unavailable('Editing is paused for this session.')
 const profile=accountFor(s,x)
 if(!profile||profile.needsLogin)return unavailable('Sign in to the original profile in Agent profiles.')
 const source=binding(s,x)
 if(!x.project||x.restart&&x.savedBinding!==source)return unavailable('The original profile or folder changed. Check this session before continuing.')
 const problem=recoveryProblem(s,x)
 if(problem)return unavailable(problem)
 if(x.conversation==='missing'||first&&(
   agentPane(x).log.length||agentPane(x).history.length||
   s.talkLog?.some(q=>q.to===x.id&&(q.checked||['running','done','check','acknowledged'].includes(q.state)))))
  return unavailable('The earlier conversation can’t be verified. Check its history before continuing.')
 if(x.conversation==='busy')return unavailable('This conversation is open in another terminal. Close it there first.')
 // An old Continue click must stay invalid even after a later Restore.
 return {...entry,source:JSON.stringify([source,x.restoreRevision||0,x.recovery])}
}
export function reopenRecipient(s,device,id,source){
 const x=s.sessions.find(row=>row.id===id)
 const offer=resumeOffer(s,device,x)
 if(!offer?.source||source!==undefined&&offer.source!==source)return false
 if(x.recovery){
  x.thread=x.recovery.thread
  x.historyCopy=x.recovery.copy
  delete x.recovery
 }
 // The same record owns the mailbox, terminal history and unsent drafts.
 // No message is marked read and no interrupted turn is replayed by opening.
 delete x.closed
 delete x.savedBinding
 if(s.talkHold?.[id]==='interrupted')delete s.talkHold[id]
 return true
}
