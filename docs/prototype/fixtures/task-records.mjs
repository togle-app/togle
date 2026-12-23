import { initialWork, profiles, sources } from './work.mjs'
import { office, officeReport } from './usage.mjs'

// A task is a saved item or an accepted source. A running session alone never
// creates a row. Resolve assignments by their host and key, never by title.
export const dinnerKey=profiles.own.runner+':rsvp'
export const releaseKey='claude:s4'
export const volunteerKey=profiles.own.runner+':volunteer'
export const initialTodos=[
  {text:'Plan the team dinner',done:false,task:dinnerKey},
  {text:'Write the release notes',done:false,task:releaseKey},
  {text:'Review the onboarding copy',done:false},
  {text:'Fix the login redirect',done:true,task:'claude:s3'},
  {text:'Send the invoice to Marta',done:true}
]
const officeAssignment={id:'office-translation',title:'Review storefront translations',key:'codex:translations',
  device:office.device,brief:'Review the German checkout labels before the release.'}
export function taskRecords(state) {
  const entries=(state.todos ?? []).map(item=>({
    id:item.workId ?? 'saved-'+item.line, title:item.text, item, done:item.done,
    device:'work', key:item.task
  }))
  for(const task of state.work?.tasks ?? initialWork.tasks){
    const source=sources[task.source]
    const session=task.related.map(id=>sources[id]).find(ref=>ref?.kind==='session')
    const refs=[task.source,...task.related].filter(id=>['message','meeting'].includes(sources[id]?.kind))
    entries.push({id:task.id,title:task.followUp || source.title,brief:task.followUp?source.title:source.body,
      source,refs,done:!!task.done,device:profiles[session?.profile ?? source.profile]?.device,key:session?.key})
  }
  if(state.twoDevices)entries.push({...officeAssignment,done:!!state.officeDone})
  return entries
}
export function taskForSession(state,key,device='work'){
  if (!key) return
  return taskRecords(state).find(row=>row.key===key && row.device===device)
}

export function resolveTask(entry,state) {
  const remote=entry.device===office.device
  const host=remote?office.name:profiles.team.host
  const session=entry.key && (remote ? (state.twoDevices?office.tasks:[]) : state.tasks)?.find(t=>t.key===entry.key)
  const report=remote && session ? officeReport(session.key) : undefined
  const messages=(report?.activity ?? session?.activity ?? []).filter(m=>m.kind==='you'||m.kind==='agent')
  const first=messages[0]?.kind==='you' ? messages[0].text : ''
  const brief=entry.brief || (first && first!==entry.title ? first : '')
  const pending=session?.pending?.[0]
  const kind=entry.done?'resolved':!session?'open':pending||session.state==='waiting'?'waiting':
    session.state==='working'?'working':session.state==='idle'?'result':'open'
  const label=({resolved:'Done',waiting:'Needs input',working:'Working',result:'Ready for review',open:entry.key?'Stopped':'To do'})[kind]
  const project=session?.folder?.trim().split(/[\\/]/).filter(Boolean).at(-1) || ''
  const progress=report?.progress || session?.progress || session?.line
  const last=messages.findLast(m=>m.kind==='agent')?.text
  const summary=kind==='waiting'?(pending?.question || 'Review in the agent'):
    kind==='working'?(progress || 'Getting started…'):kind==='result'?(session.line || last):
    entry.done?(last || 'Completed'):entry.source?.title || (entry.key?'Session unavailable':'')
  const ref=session && {device:entry.device,host,project}
  return {...entry,kind,label,session:ref,host,agent:session,summary,brief,pending,progress,
    messages:first ? messages.slice(1) : messages,
    text:[entry.title,label,summary,entry.source?.key,entry.source?.service,brief,session?.agent,project,ref?.host].filter(Boolean).join(' ')}
}

// Retain the order across polling, progress text and tab changes. Finishing a
// turn makes a linked task reviewable. Only the user can resolve the task.
export function orderedTasks(state,previous=new Map(),now=Date.now()) {
  const stamps=new Map()
  let newest=now
  for (const row of previous.values()) newest=Math.max(newest,row.changed+1)
  const rows=taskRecords(state).map(item=>{
    const row=resolveTask(item,state)
    const prior=previous.get(row.id)
    const signature=[row.kind,row.device,row.key,row.pending?.id].join('/')
    const at=row.agent?.updatedAt || item.item?.createdAt || 0
    const changed=prior ? prior.signature===signature ? prior.changed : newest++ : at
    stamps.set(row.id,{signature,changed})
    return {...row,changed,session:row.session && {...row.session,changed}}
  })
  return {rows:rows.sort((a,b)=>b.changed-a.changed),stamps}
}
