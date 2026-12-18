import type { TaskFilter } from './work'

/** Tasks keeps each item's native actions. Only the display order and filtering are shared. */
export type TaskKind = 'waiting' | 'result' | 'open' | 'note' | 'followup' | 'resolved' | 'scheduled' | 'paused' | 'recent'
export type TaskRow<T> = { id:string; kind:TaskKind; text:string; content:T }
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
  waiting:'Important', result:'Important', open:'Important',
  followup:'Suggested', note:'Suggested', resolved:'Resolved',
  scheduled:'Scheduled', paused:'Scheduled', recent:'Recent runs'
}
const filters = {
  'Needs input':['waiting'], 'Open tasks':['open','result'], Resolved:['resolved'],
  'Meeting notes':['note'], 'Follow-ups':['followup'], Active:['scheduled'], Paused:['paused']
} satisfies Record<string,TaskKind[]>
export type TaskStatus = keyof typeof filters
export const taskStatuses:Record<TaskFilter,TaskStatus[]> = {
  All:['Needs input','Open tasks','Resolved'], Suggested:['Meeting notes','Follow-ups'], Scheduled:['Active','Paused']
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
  | {type:'fold'; group:TaskGroup; closed:boolean}

export function taskListState(tab:TaskFilter='All'):TaskListState {
  return {tab,query:'',searching:false,folded:tab==='All'?{Suggested:true,Scheduled:true,'Recent runs':true}:{}}
}
// A search or filter can reveal a folded item without changing how the
// user arranged All. Restore the groups when the last filter goes away.
function refine(state:TaskListState,query:string,status?:TaskStatus):TaskListState {
  const saved = state.beforeSearch ?? state.folded
  const active = !!query.trim() || !!status
  return {...state,query,status,folded:active?{}:saved,beforeSearch:active?saved:undefined}
}

export function taskListReducer(state:TaskListState, action:TaskListAction):TaskListState {
  switch (action.type) {
    case 'tab': return taskListState(action.tab)
    case 'search': return {...refine(state,'',state.status),searching:action.open}
    case 'query': return refine(state,action.text,state.status)
    case 'status': return refine(state,state.query,action.status)
    case 'fold': return {...state,folded:{...state.folded,[action.group]:action.closed}}
  }
}

export function taskSections<T>(rows:TaskRow<T>[], state:TaskListState) {
  const {tab,status,folded} = state
  const query = state.query.trim().toLocaleLowerCase()
  const byGroup = new Map<TaskGroup,TaskRow<T>[]>()
  for (const row of rows) {
    const name = groupFor[row.kind]
    if (tab !== 'All' && name !== tab) continue
    if (status && !(filters[status] as TaskKind[]).includes(row.kind)) continue
    if (query && !row.text.toLocaleLowerCase().includes(query)) continue
    if (!byGroup.has(name)) byGroup.set(name,[])
    byGroup.get(name)!.push(row)
  }
  const sections = groups.flatMap(name => {
    const items = byGroup.get(name)
    if (!items?.length) return []
    return [{name, items, closed:tab === 'All' && !!folded[name]}]
  })
  return {sections,emptyText:query || status ? noMatches[tab] : empty[tab]}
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
