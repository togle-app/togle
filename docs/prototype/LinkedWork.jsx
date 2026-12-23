import { useLayoutEffect, useSyncExternalStore } from 'react'
import { profiles, sources, sessionFor, initialWork, linkedTask, changeWork } from './fixtures/work.mjs'
import { canDiscuss, reviews } from './fixtures/reviews.mjs'
import { showTodo } from './schedule-view'
import { Icon } from '@app/Icon'
import { taskForSession, taskRecords } from './fixtures/task-records.mjs'
import './linked-work.css'

const preview=window.parent.preview
const phone=window.frameElement.id==='phone'
export { Inbox } from './Inbox'
export const navigate=(page,id)=>preview[phone?'phone':'desktop'].navigate(page,id)
export const useWork=()=>useSyncExternalStore(preview.subscribe,preview.get).work ?? initialWork
export function change(action) {
  return preview.updateWork(work=>changeWork(work ?? initialWork,action))
}

// Selection and scrolling belong to this window. The task and its links are shared.
let selection
const listeners=new Set()
const subscribe=fn=>{listeners.add(fn); return ()=>listeners.delete(fn)}
export function useSelection() { return useSyncExternalStore(subscribe,()=>selection) }
export function selectWork(id) {
  selection=id
  for (const fn of listeners) fn()
}

// Use the same open-session callback as a tap in the Tasks list.
export function usePhoneNavigation({devices,openSession,setTab,showTasks,desktop}) {
  useLayoutEffect(()=>{
    preview.phonePage=(page,id)=>{
      desktop?.client.home()
      if (page==='session' || page==='terminal') {
        if (page==='terminal') id ??= 'claude:storefront'
        const profile=profiles[sessionFor(id)?.[1].profile]
        const host=devices.find(device=>device.device===profile?.device) ?? devices.find(device=>device.tasks?.some(task=>task.key===id))
        const task=host?.tasks?.find(row=>row.key===id)
        const linked=page==='session' && taskForSession(preview.get(),id,host?.device)
        if (linked) { showTodo('All',linked.id); setTab('Tasks'); return }
        if (task) return openSession(host,task,'Agents')
      }
      if (page==='agents') return showTasks('devices')
      if (['tasks','todo','scheduled','waiting'].includes(page)) showTodo(page==='scheduled'?'Scheduled':'All',id)
      const tabs={geni:'Ask Geni',inbox:'Inbox',meetings:'Meetings'}
      if (page==='tasks' && id) setTab('Tasks')
      else if (tabs[page]) setTab(tabs[page])
      else showTasks()
    }
    return ()=>{delete preview.phonePage}
  })
}

export function WorkIcon({name,size=16,color='currentColor'}) {
  const paths={
    Chat:'M20 12a8 8 0 0 1-8 8 9 9 0 0 1-4-.9L3 21l1.8-5A8 8 0 1 1 20 12Z',
    Inbox:'M3 13l3-8h12l3 8v6H3zM3 13h5l2 3h4l2-3h5',
    Meetings:'M7 3v4M17 3v4M3 10h18M5 5h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V7q0-2 2-2z',
    open:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0',
    resolved:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M7.5 12l3 3 6-6',
    more:'m9 6 6 6-6 6'
  }
  return <svg aria-hidden="true" width={size} height={size} fill="none" stroke={color}
    viewBox="0 0 24 24" strokeLinecap="round" strokeLinejoin="round" strokeWidth="1.7"><path d={paths[name]}/></svg>
}

// Run history and Geni open the matching Inbox chat in this window.
export function openDiscussion(review,close,general=false) {
  close?.()
  navigate('inbox',general?review.agentKey:review.source)
}

export function ChatWith({review,choose=false,close}) {
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  const available=canDiscuss(review,state)
  const role=review.role.replace('Email','email')
  const label='Chat with '+review.profile.name+' '+role
  const caption=choose?review.profile.name:'Chat with '+role
  return <button type="button" className="small review-talk" onClick={()=>openDiscussion(review,close,choose)}
    disabled={!available} aria-label={label} title={available?label:'Reconnect the original profile to continue'}>
    <WorkIcon name="Chat" size={15}/>{available?caption:'Unavailable'}
  </button>
}

export function TaskCount({mobile=false}) {
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  const waiting=taskRecords(state).filter(t=>!t.done && t.key && state.tasks?.some(s=>s.key===t.key && s.state==='waiting')).length
  if (!waiting) return null
  return <span className={mobile?'inbox-count-mobile':'nav-count'} aria-label={waiting+' waiting for you'}>{waiting}</span>
}

export function IfUnlinked({sessionKey,children}) {
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  return taskForSession(state,sessionKey)?null:children
}

export function OpenTask({sessionKey,device}) {
  const state=useSyncExternalStore(preview.subscribe,preview.get)
  const assignment=taskForSession(state,sessionKey,device)
  if (!assignment) return null
  return <button type="button" className="small task-destination" onClick={()=>navigate('tasks',assignment.id)}
    title="Open this task in Tasks"><Icon name="todo" size={15}/>Open task</button>
}

export function InboxCount({mobile=false}) {
  const work=useWork()
  const count=reviews.filter(review=>!work.handled.includes(review.source)).length
  if (!count) return null
  return <span className={mobile?'inbox-count-mobile':'nav-count inbox-count'} aria-label={count+' open messages'}>{count}</span>
}

export function TaskButton({id}) {
  const task=linkedTask(useWork(),id)
  function follow() {
    const state=change({type:'make',id})
    navigate('tasks',linkedTask(state,id).id)
  }
  return task?<button type="button" className="small" onClick={()=>navigate('tasks',task.id)}>
    View task{sources[task.source].key?' · '+sources[task.source].key:''}
  </button>:<button type="button" className="small" onClick={follow}>Make task</button>
}

export function SessionTask({sessionKey}) {
  const work=useWork()
  const pair=sessionFor(sessionKey)
  const task=pair && linkedTask(work,pair[0])
  if (!task) return null
  const issue=sources[task.source]
  return <button className="source-session link" type="button"
    onClick={()=>navigate('tasks',task.id)} title={issue.title} aria-label={'View task '+issue.key}>
    {issue.key}
  </button>
}
