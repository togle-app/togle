import { checkQuery } from '../../../src/main/geni/validation'
import { chatNotices } from '@shared/geni-notices'
import { needsYou } from '@shared/runner'
import { geniRequestId } from '@shared/geni'
import { profileEntries } from './work.mjs'
import { usage } from './usage.mjs'

const preview = window.parent.preview
const host = 'Work laptop'
const epoch=geniRequestId()
export const connected = value=>['chatgpt','api'].includes(value)

// Match GeniClient's request boundary without sending prompts to a service.
// Private phases must have the local call ID and a desktop owner.
export function meetingPrompt(event,text,{live,after,additional}={}) {
  const prompt={id:geniRequestId(),mode:'meeting',text,event,live,after,additional}
  checkQuery({op:'ask',epoch,prompt},window.frameElement.id==='desktop')
  const row=preview.get().work.calendar.events.find(item=>item.id===event)
  if (!row || row.cancelled || live && (row.call!==live || row.endedAt) || after && (row.call!==after || !row.endedAt))
    throw Error('Reopen this meeting before asking Geni.')
  if (additional?.some(id=>!preview.get().tasks?.some(session=>session.key===id)))
    throw Error('A source is no longer shared. Review your meeting sources.')
  return prompt
}

// Plain language for the two permission requests in the UI fixture.
export function describeDecision(task) {
  const request=task.pending?.[0]
  if (request?.command==='npm run migrate') return 'Codex needs permission to run a database migration for “'+task.title+'”.'
  if (request?.command==='rm -rf build') return 'For “'+task.title+'”, Claude Code needs permission to permanently delete the files inside.'
  return '“'+task.title+'” needs your input.'+(request?.danger?' '+request.danger:'')
}

export function pendingNotices(tasks) {
  const sessions=(tasks ?? []).filter(needsYou).map(task=>({
    id:task.key, title:task.title, agent:task.agent, host, state:task.state, requests:task.pending ?? []
  }))
  const insights=sessions.map(s=>({
    id:JSON.stringify([s.id,s.requests.map(r=>r.id)]),kind:'waiting',sources:[s.id],priority:1
  }))
  return chatNotices({sessions,insights})
}

function snapshot() {
  const state=preview.get()
  const {connection,jobs,tasks=[],sharedLimit}=state
  const now=Date.now()
  const unread=state.accountCase ? [] : pendingNotices(tasks).filter(row=>!state.readNotices?.includes(row.id))
  const workers=profileEntries(state).map(([key,p],index)=>{
    const device=p.device==='work'?'local':p.device
    const runner=p.runner
    const personal=key==='own'
    const rows=tasks.filter(task=>task.runner===runner && device==='local')
    return {
      id:device+'/'+runner,host:p.host,device,runner,name:p.agent,account:p.name,
      scope:key,project:personal?'Volunteer site':'Storefront',folder:personal?'~/code/volunteer-site':'~/code/storefront',
      online:true,start:true,auto:false,busy:rows.filter(row=>row.state==='working').length,mailbox:false,
      confirmed:true,login:{state:'observed',tag:(index+1).toString(16).padStart(32,'0')},
      pool:sharedLimit && (key==='team' || key==='office')?'sample-work-limit':undefined,
      windows:usage[runner].limits,measuredAt:now
    }
  })
  return {
    notices:{count:unread.length,version:'preview'},
    revision:1, now, host, zone:Intl.DateTimeFormat().resolvedOptions().timeZone,
    enabled:true, paused:false, proactive:false, epoch, reserve:10, reused:0, goal:null,
    assistant:'Geni', presence:{active:[], suggestions:'off'},
    connection:{name:connection==='api'?'API key':'ChatGPT',model:'Sample model',chatModel:null,available:connected(connection),
      tools:true,windows:[],tokens:{requests:0,input:0,output:0,cached:0}},
    workers,sessions:tasks.map(task=>({
      id:task.key,key:task.key,title:task.title,runner:task.runner,project:task.folder,
      host,device:'local',online:true,read:true,send:true,stop:true,version:'preview',
      agent:task.agent,at:task.updatedAt,state:task.state,status:task.state,
      line:task.line,requests:[],yolo:{enabled:false,change:true}
    })),
    activity:[], insights:[], runs:state.runs ?? [], schedules:jobs, skills:[], todos:state.todos ?? [],
    work:{inbox:[],links:state.links ?? [],suggestions:[]},
    events:state.work?.calendar?.events || [], calendars:state.work?.calendar?.calendars || []
  }
}

export async function dispatch(query) {
  const {op}=query
  if (op==='snapshot') return {op,data:snapshot()}
  if (op==='history' && query.event) {
    checkQuery(query,window.frameElement.id==='desktop')
    const rows=preview.get().work?.meetings?.[query.event]?.turns || []
    return {op,data:rows.flatMap(({id,at,question,answer})=>[
      {id,at,role:'user',text:question},{id:'answer-'+id,at,role:'assistant',text:answer}
    ])}
  }
  if (op==='change') {
    const change=query.request.change
    if (change.op==='call' && change.call.timing==='now') {
      const worker=snapshot().workers.find(row=>row.id===change.call.target)
      if (!worker) throw Error('Choose an available profile.')
      return {op,data:preview.runSample(change.call,worker)}
    }
    if (change.op==='link-work' || change.op==='unlink-work') return {op,data:await preview.linkReport(change)}
    if (change.op==='todo' && change.change.action==='done') return {op,data:await preview.finishTodo(change.change)}
    if (['save-event','cancel-event','calendar','calendar-agent','sync','sources'].includes(change.op))
      return {op,data:await preview.plan(change,window.frameElement.id==='desktop')}
    return {op,data:preview.change(change)}
  }
  return {op,data:[]}
}
