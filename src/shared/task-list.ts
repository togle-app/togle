import type { TaskFilter, WorkLink } from './work'
import type { TodoItem } from './todo'
import { remoteTaskKey } from './reach'
import { sessionStatus, type SessionStatus } from './session-status'

/** Tasks keeps each item's native actions. Only the display order and filtering are shared. */
export type TaskKind = 'working' | 'waiting' | 'result' | 'open' | 'note' | 'followup' | 'resolved' | 'scheduled' | 'paused' | 'recent'
export type TaskRow<T> = { id:string; kind:TaskKind; text:string; content:T; link?:string; changed?:number; session?: TaskSession }
export type TaskFeed<T> = {
  rows:TaskRow<T>[]
  destination?:unknown
  tab?:TaskFilter
  context?:string
  schedule(text:string):void
  start?(text:string):void
  changeTab?(tab:TaskFilter):void
  overlays?:T
  empty?:Partial<Record<TaskFilter,T>>
}

const groups = ['Important','Suggested','Resolved','Scheduled','Recent runs'] as const
export type TaskGroup = typeof groups[number]
const groupFor:Record<TaskKind,TaskGroup> = {
  working:'Important', waiting:'Important', result:'Important', open:'Important',
  followup:'Suggested', note:'Suggested', resolved:'Resolved',
  scheduled:'Scheduled', paused:'Scheduled', recent:'Recent runs'
}
const filters = {
  'Needs input':['waiting'], Working:['working'], 'Ready for review':['result'], 'Open tasks':['open','result','working'], Resolved:['resolved'],
  'Meeting notes':['note'], 'Follow-ups':['followup'], Active:['scheduled'], Paused:['paused']
} satisfies Record<string,TaskKind[]>
export type TaskStatus = keyof typeof filters
export const taskStatuses:Record<TaskFilter,TaskStatus[]> = {
  All:['Needs input','Working','Ready for review','Open tasks','Resolved'], Suggested:['Meeting notes','Follow-ups'], Scheduled:['Active','Paused']
}
export const taskSearch:Record<TaskFilter,string> = {All:'Search tasks',Suggested:'Search suggestions',Scheduled:'Search schedules'}
const empty:Record<TaskFilter,string> = {
  All:'Nothing on your list. Add a task to get started.',
  Suggested:'No suggested tasks yet. Meeting follow-ups will appear here.',
  Scheduled:'No schedules yet. Ask Geni to schedule a task.'
}
const noMatches:Record<TaskFilter,string> = {All:'No matching tasks.',Suggested:'No matching suggestions.',Scheduled:'No matching schedules.'}

export type TaskListState = {
  tab:TaskFilter
  status?:TaskStatus
  device?:string
  project?:string
  query:string
  searching:boolean
  folded:Partial<Record<TaskGroup,boolean>>
  beforeSearch?:Partial<Record<TaskGroup,boolean>>
}
export type TaskListAction =
  | {type:'tab'; tab:TaskFilter}
  | {type:'search'; open:boolean}
  | {type:'query'; text:string}
  | {type:'status'; status?:TaskStatus}
  | {type:'tag'; tag:'device'|'project'; value?:string}
  | {type:'fold'; group:TaskGroup; closed:boolean}

export function taskListState(tab:TaskFilter='All'):TaskListState {
  return {tab,query:'',searching:false,folded:tab==='All'?{Resolved:true}:{}}
}
// A search or filter can reveal a folded item without changing how the
// user arranged All. Restore the groups when the last filter goes away.
function refine(state:TaskListState,query:string,status?:TaskStatus):TaskListState {
  const saved = state.beforeSearch ?? state.folded
  const active = !!query.trim() || !!status || !!state.device || !!state.project
  return {...state,query,status,folded:active?{}:saved,beforeSearch:active?saved:undefined}
}

export function taskListReducer(state:TaskListState, action:TaskListAction):TaskListState {
  switch (action.type) {
    case 'tab': return taskListState(action.tab)
    case 'search': return {...refine(state,'',state.status),searching:action.open}
    case 'query': return refine(state,action.text,state.status)
    case 'status': return refine(state,state.query,action.status)
    case 'tag': return refine({...state,[action.tag]:action.value},state.query,state.status)
    case 'fold': return {...state,folded:{...state.folded,[action.group]:action.closed}}
  }
}

export function taskSections<T>(rows:TaskRow<T>[], state:TaskListState) {
  const {tab,status,folded} = state
  const query = state.query.trim().toLocaleLowerCase()
  const byGroup = new Map<TaskGroup,TaskRow<T>[]>()
  for (const row of rows) {
    if (state.device && row.session?.device !== state.device) continue
    if (state.project && row.session?.project.toLowerCase() !== state.project) continue
    const name = groupFor[row.kind]
    if (tab === 'All' ? name !== 'Important' && name !== 'Resolved'
      : name !== tab && !(tab === 'Scheduled' && name === 'Recent runs')) continue
    if (status && !(filters[status] as TaskKind[]).includes(row.kind)) continue
    if (query && !row.text.toLocaleLowerCase().includes(query)) continue
    if (!byGroup.has(name)) byGroup.set(name,[])
    byGroup.get(name)!.push(row)
  }
  const sections = groups.flatMap(name => {
    const items = byGroup.get(name)
    if (!items?.length) return []
    if (tab === 'All' && (name === 'Important' || name === 'Resolved')) {
      items.sort((a,b) => (b.changed ?? 0) - (a.changed ?? 0))
    }
    return [{name, items, closed:tab === 'All' && !!folded[name]}]
  })
  return {sections,emptyText:query || status || state.device || state.project ? noMatches[tab] : empty[tab]}
}

/** Only use a recorded update time. Plain Markdown tasks have no timestamp. */
export function taskAge(at:number | undefined,now=Date.now()):string {
  if (!at || !Number.isFinite(at) || at < 0) return ''
  const minutes = Math.floor((now-at)/60000)
  if (minutes < 1) return 'now'
  if (minutes < 60) return minutes+'m'
  if (minutes < 1440) return Math.floor(minutes/60)+'h'
  if (minutes < 10080) return Math.floor(minutes/1440)+'d'
  return Math.floor(minutes/10080)+'w'
}

// A project is a display tag, never a path or an address for an action.
// Hosts share only their folder name. The host ID remains part of every task key.
export type TaskSession = {
  device: string
  host: string
  project: string
  account: string
  online: boolean
}
export type SessionSource = TaskSession & {
  key: string
  task: SessionStatus & {
    updatedAt?: number
    line: string
    title: string
    pending?: readonly { kind: string; id?: string; question?: string; questions?: readonly {text:string}[] }[]
  }
}

export type TaskRecord = Omit<TaskRow<never>, 'content'> & {
  item: TodoItem
  kind: 'open' | 'working' | 'waiting' | 'result' | 'resolved'
  summary: string
  label: string
  changed: number
}

export type TaskStamp = { changed:number; signature?:string; link?:string; done:boolean }

export function projectTag(folder: string): string {
  return folder.trim().split(/[\\/]/).filter(Boolean).pop()?.normalize('NFC') || ''
}

/** A direct assignment takes precedence over related work. On a phone,
 * unqualified session IDs are local to the desktop that owns the list. */
export function taskAssignment(item:TodoItem, links?:readonly WorkLink[], host?:string) {
  const key = item.task || (item.workId && links?.find(ref=>ref.kind==='session' && ref.workId===item.workId)?.id)
  return key && host && !key.startsWith('remote:') ? remoteTaskKey(host,key) : key
}

/** Count each request once, in the tab where the user can respond. */
export function taskBadges(keys:readonly string[], items:readonly TodoItem[], links?:readonly WorkLink[], host?:string) {
  const pending = new Set(keys)
  const total = pending.size
  for (const item of items) {
    const key = !item.done && taskAssignment(item,links,host)
    if (key) pending.delete(key)
  }
  return {waiting:total-pending.size, agentWaiting:pending.size}
}

/** Plain Markdown has no durable ID. Use the words and occurrence so inserting
 * a line above the selected item cannot open an unrelated conversation. */
export function taskIdentity(item:TodoItem) {
  return item.workId ? 'work/'+item.workId : item.task ? 'assigned/'+item.task : 'saved/'+item.text
}

function taskState(item:TodoItem,link?:string,source?:SessionSource):Pick<TaskRecord,'kind'|'label'|'summary'> {
  if (item.done) return {kind:'resolved',label:'Done',summary:''}
  if (!source) return {kind:'open',label:'To do',summary:link ? 'Session unavailable' : ''}
  if (!source.online) return {kind:'open',label:'Offline',summary:source.host}
  const {task} = source
  const {state,label} = sessionStatus(task)
  const request = task.pending?.[0]
  if (state==='waiting' || request) {
    const summary = request?.question || request?.questions?.[0]?.text ||
      (request?.kind==='edit' ? 'Review changes' : request ? 'Review request' : 'Review in the agent')
    return {kind:'waiting',label:'Needs input',summary}
  }
  if (state==='working' || state==='watching')
    return {kind:'working',label:'Working',summary:state==='watching' ? 'Waiting for an update' : task.line}
  if (state==='idle') return {kind:'result',label:'Ready for review',summary:task.line}
  return {kind:'open',label:state==='failed' ? 'Needs attention' : 'Stopped',summary:state==='failed' ? label : ''}
}

/** Start from the saved list, never from the agent catalog. Reading a reply
 * doesn't complete a task. A progress line, poll or reconnect doesn't move it. */
export function taskRecords(previous:ReadonlyMap<string,TaskStamp>, items:readonly TodoItem[],
  links:readonly WorkLink[] | undefined, sources:readonly SessionSource[], now:number, host?:string) {
  const byKey = new Map(sources.map(source=>[source.key,source]))
  const stamps = new Map<string,TaskStamp>()
  const moves: {row:TaskRecord; at:number}[] = []
  let newest = now
  for (const stamp of previous.values()) newest = Math.max(newest,stamp.changed+1)
  const rows = items.map((item):TaskRecord=>{
    const base = taskIdentity(item)
    const id = stamps.has(base) ? 'duplicate/'+item.line+'/'+base : base
    const link = taskAssignment(item,links,host)
    const source = link ? byKey.get(link) : undefined
    const session = source && {device:source.device,host:source.host,project:projectTag(source.project),
      account:source.account,online:source.online}
    const {kind,label,summary:line} = taskState(item,link,source)
    const summary = line?.replace(/\s+/g,' ').trim() || ''
    const old = previous.get(id)
    const signature = item.done ? 'done' : !source?.online ? old?.signature :
      JSON.stringify([kind,label,kind==='waiting' ? source.task.pending?.[0]?.id : undefined])
    const at = source?.task.updatedAt ?? 0
    const initial = Number.isFinite(at) ? Math.min(Math.max(at,0),now) : 0
    const changed = old?.changed || initial
    const text = [item.text,label,summary,session?.host,session?.project,session?.account,source?.task.title].filter(Boolean).join(' ')
    const row = {id,item,kind,label,summary,link,session,changed,text}
    stamps.set(id,{signature,link,done:item.done,changed})
    if (old && (old.done!==item.done || old.link!==link || old.signature && old.signature!==signature))
      moves.push({row,at:initial})
    return row
  })
  for (const {row} of moves.sort((a,b)=>a.at-b.at)) {
    row.changed = newest++
    stamps.get(row.id)!.changed = row.changed
  }
  return {rows:rows.sort((a,b)=>b.changed-a.changed),stamps}
}

export function taskTags<T>(rows: readonly TaskRow<T>[]) {
  const devices = new Map<string, string>(), projects = new Map<string, string>()
  for (const {session} of rows) if (session) {
    devices.set(session.device, session.host)
    if (session.project) projects.set(session.project.toLowerCase(), session.project)
  }
  const tags = (map:Map<string,string>) => Array.from(map, ([id,name]) => ({id,name})).sort((a,b)=>a.name.localeCompare(b.name))
  return {devices: tags(devices), projects: tags(projects)}
}
