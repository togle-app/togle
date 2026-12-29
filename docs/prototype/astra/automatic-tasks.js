import {profilesFor,uid} from './model.js'
import {geniHost} from './host-geni.js'
import {checkSettings,checkCandidates,checkLimit,checkReference,checksAccess,checkContext,checksProblem,applyChecks,nextDelivery} from './task-checks.js'

// A request covers the eligible tasks that exist now, on one computer and
// account. New reminders, private phone notes and other accounts stay out.
export function workIntent(input){
 const text=input.trim().replace(/[.!?]+$/,'').replace(/^please\s+/i,'')
 if(/^(?:stop after this task|stop (?:automatic tasks|working through (?:my )?(?:tasks|to-?dos))|cancel remaining tasks)$/i.test(text))return {kind:'checks',stop:true}
 if(/^(?:do|start|work on|handle|take care of) (?:this|the current) task(?: for me)?$/i.test(text))return {kind:'checks',single:true}
 const all=text.match(/^(?:work through|go through|take care of|do|handle|start|finish|process) (?:all )?(?:my |the )?(?:(work|personal) )?(?:open |remaining |pending )?(?:to-?dos|tasks|to-?do list)(?: (?:for me|one at a time))?$/i)
 return all?{kind:'checks',account:all[1]?.toLowerCase()||'work'}:null
}
function dispatch(s,device,plan,action,record){
 const error=checksProblem(s,device,plan,action)
 if(error)return {error}
 const group=uid()
 const next=nextDelivery(s,device,plan,action,group)
 if(!next||!applyChecks(s,device,plan,action,group))return {error:'The task changed. Ask again to use the latest version.'}
 const state=checkSettings(s,plan.host)
 state.automatic={...record,last:next.taskId,started:record.started+1}
 return {delivery:next,device,host:plan.host,request:record.id}
}
export function requestWork(s,device,intent,{locations=[],host,taskId}={}){
 const current=intent.single&&s.tasks.find(t=>t.id===taskId&&t.host!=='phone')
 const target=current?.host||host||geniHost(s,device)
 const problem=checksAccess(s,device,target)
 if(problem)return {error:problem}
 const state=checkSettings(s,target)
 if(intent.stop||intent.cadence==='off')return stopWork(s,device,target,state.automatic?.id)?
  {stopped:true,host:target}:{error:'No further tasks are waiting to start.'}
 if(state.queue)return {request:state.automatic?.id,host:target}
 if(intent.single&&!current)return {error:'Open an unassigned task on a computer first.'}
 const account=current?.account||intent.account||'work'
 const tasks=checkCandidates(s,device,target,account).filter(t=>!current||t.id===current.id)
 if(!tasks.length)return {error:current?'This task needs your attention or already has an agent.':
  'There are no available '+(account==='work'?'Work':'Personal')+' tasks here. Your other tasks are unchanged.'}
 const worker=profilesFor(target,account,s).find(p=>p.tool==='Codex')
 if(!worker)return {error:'There’s no available agent for these tasks on this computer.'}
 const project=locations.find(p=>p.host===target&&p.account===account)?.folder||
  s.sessions.find(x=>x.host===target&&x.account===account)?.project||'workspace'
 const items=tasks.slice(0,checkLimit).map(checkReference)
 const plan={...checkContext(s,device,target),cadence:'afterReply',account,profile:worker.id,tool:worker.tool,project,items}
 return dispatch(s,device,plan,'start',{id:uid(),device,account,started:0,count:items.length,extra:tasks.length-items.length})
}
export function stopWork(s,device,host,request){
 const state=checkSettings(s,host)
 if(!state.queue||!request||state.automatic?.id!==request||checksAccess(s,device,host))return false
 const record=state.automatic
 if(!applyChecks(s,device,{...checkContext(s,device,host),cadence:state.cadence},'clear'))return false
 s.taskChecks[host].automatic={...record,stopped:true}
 return true
}
// Called by the shared workspace, never by a device panel or chat render.
// A late or duplicate reply cannot start a second copy of the next task.
export function afterTaskReply(s,host,taskId,groupId){
 const state=checkSettings(s,host)
 const {queue,automatic:record}=state
 if(!record||!queue||record.last!==taskId||queue.previous.groupId!==groupId)return null
 const plan={...checkContext(s,record.device,host),cadence:state.cadence}
 const outcome=dispatch(s,record.device,plan,'advance',record)
 if(outcome.error){
  state.version++
  state.queue=null
  state.automatic={...record,error:outcome.error}
 }
 return outcome
}
