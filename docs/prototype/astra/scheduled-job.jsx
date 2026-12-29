import React,{useState} from 'react'
import {accounts} from './model.js'
import {addReportTask,scheduleTiming} from './task-views.js'
import {fullPath} from './projects.js'
import {canEditJob,changeJob,jobAccess,jobActionProblem,jobReference,scheduleFromText,scheduleText} from './scheduled-job.js'
import {Btn,Host,I,Orb,Status,useDesk} from './ui'

export function ScheduleRequest({editing,done}){
 const {s,v,device,locations,change,go,notify,navigate}=useDesk()
 const [original]=useState(editing)
 const [editText,setEditText]=useState(()=>editing?scheduleText(s,editing):'')
 const input=editing?editText:v.scheduleDrafts?.[v.host]||''
 const setInput=value=>editing?setEditText(value):navigate(old=>({scheduleDrafts:{...old.scheduleDrafts,[v.host]:value}}))
 const [error,setError]=useState('')
 const stale=original&&(!canEditJob(s,device,editing)||editing.version!==original.version)
 function send(){
  if(!input.trim()||stale)return
  const result=change(d=>scheduleFromText(d,device,input,{locations,editing:original,host:v.host==='all'?undefined:v.host}))
  if(result.error){setError(result.error);return}
  setInput('');setError('')
  if(done)done()
  go('tasks',null,{taskTab:'scheduled',host:'all',routineId:result.jobId,detail:true,taskQuery:''})
  notify(editing?'Schedule updated':'Scheduled with Geni')
 }
 return <div className="task-request">
  <div className="row">
   <Orb s={19}/>
   <textarea className="grow" aria-label={editing?'Change what or when':'What should Geni do and when?'} rows={editing?3:1} autoFocus={!!editing}
    placeholder="Review builds daily at 9 AM" disabled={!!stale} value={stale?'':input}
    onChange={e=>{setInput(e.target.value);setError('')}}
    onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();send()}}}/>
   <Btn kind="send" icon="arrowUp" label={editing?'Save changes':'Schedule task'} disabled={!!stale||!input.trim()} onClick={send}/>
  </div>
  {stale?<small role="alert">This schedule changed. Close this edit and try again.</small>:error?<small role="alert">{error}</small>:null}
  {editing&&<Btn kind="text" onClick={done}>Cancel</Btn>}
 </div>
}

export function ScheduledDetails({job}){
 const {s,device,change,notify,navigate,narrow,show,trial,go}=useDesk()
 const [pending,confirm]=useState(null)
 const [editing,edit]=useState(false)
 const access=jobAccess(s,device,job.host)
 const editable=canEditJob(s,device,job)
 const toggle=job.active?'pause':'resume'
 const problem=job.next&&jobActionProblem(s,device,job,toggle)
 const reference=jobReference(s,device,job)
 function apply(action,ref=reference){
  if(!change(d=>changeJob(d,device,ref,action))){notify('This task changed. Please try again.');return}
  confirm(null)
  if(action==='remove'){navigate({routineId:null,detail:!narrow});notify('Schedule removed')}
 }
 const stale=pending&&jobActionProblem(s,device,pending.job,pending.action)
 return <>
  <div className="row wrap schedule-time">{job.next&&job.active&&!access?<I n="clock" s={17}/>:<Status value={!job.next?'done':!job.active?'idle':'waiting'} iconOnly/>}
   <b>{!job.next?'Completed':!job.active?'Paused':access?'Needs attention':'Next run'}</b>
   {job.next&&<span>{scheduleTiming(job)}</span>}</div>
  {(access||problem)&&<p className="warning">{access||problem}</p>}
  {editing?<ScheduleRequest editing={job} done={()=>edit(false)}/>:pending?<div className="reviewbox schedule-review">
   <b>{pending.action==='remove'?'Remove this schedule and its history?':'Run once now on '+s.devices[job.host].name+'?'}</b>
   {stale?<p className="warning">{stale}</p>:<small>{pending.action==='remove'?'Future runs end on all devices.':'The next scheduled run stays the same.'}</small>}
   <div className="row wrap"><Btn onClick={()=>confirm(null)}>Cancel</Btn><Btn kind="primary" disabled={!!stale} onClick={()=>apply(pending.action,pending.job)}>{pending.action==='remove'?'Remove schedule':'Confirm run'}</Btn></div>
  </div>:<div className="row wrap">
   {job.next&&<Btn kind="outline" disabled={!!problem} onClick={()=>apply(toggle)}>{job.active?'Pause':'Resume'}</Btn>}
   {editable&&<><Btn kind="soft" onClick={()=>edit(true)}>Edit</Btn>
    <Btn kind="quiet" onClick={()=>confirm({action:'remove',job:reference})}>Remove</Btn></>}
   {access&&<Btn kind="soft" onClick={()=>show('settings',{tab:'devices',host:job.host})}>Check devices</Btn>}
  </div>}
  <details className="schedule-info">
   <summary>Details</summary>
   <p><Host id={job.host}/> · {accounts[job.account].name} · {job.tool}</p>
   <small>{fullPath(job.host,job.project)}</small>
   {editable&&<p>{s.jobInstructions?.[job.id]}</p>}
   {job.next&&<Btn kind="outline" disabled={!!pending||editing||!!jobActionProblem(s,device,job,'run')} onClick={()=>confirm({action:'run',job:reference})}>Run now</Btn>}
  </details>
  <div className="row wrap schedule-log"><h3 className="grow">Run history</h3>
   {trial&&job.next&&<Btn kind="quiet" icon="clock" disabled={!!pending||editing||!!jobActionProblem(s,device,job,'preview')} onClick={()=>apply('preview')}>Preview next run</Btn>}
  </div>
  {!job.history.length&&<p className="meta">No runs yet.</p>}
  {job.history.map((r,i)=>{
   const task=s.tasks.find(t=>t.scheduleId===job.id&&t.runId===r.id&&t.host===job.host&&t.account===job.account)
   return <div key={r.id||i} className="schedule-review schedule-run">
   <div className="row wrap"><Status value={r.state==='Ready'?'done':'waiting'} iconOnly/>
    <b>{r.state} · {r.scheduled?'Scheduled':'Manual'}</b><span className="grow"/>
    <small>{r.when} · {job.zone}</small>
   </div>
   <p>{r.summary}</p>
   {task?<Btn kind="text" icon="tasks" onClick={()=>go('tasks',task.id)}>Open task</Btn>:
    r.state==='Ready'&&r.id&&<Btn kind="text" icon="addTask" disabled={!!access||editing||!!pending} onClick={()=>{
     const id=change(d=>addReportTask(d,device,{...reference,account:job.account},r.id))
     if(id)go('tasks',id)
     else notify('This report changed. Reopen the schedule.')
    }}>Add follow-up</Btn>}
  </div>})}
 </>
}
