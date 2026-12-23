import { useSyncExternalStore } from 'react'

// The filter belongs to this window. Both windows share the sample jobs.
let view={tab:'All'}
const listeners=new Set()
function subscribe(fn) {
  listeners.add(fn)
  return ()=>listeners.delete(fn)
}
export function showTodo(next='All',history) {
  view={tab:next,history}
  for (const fn of listeners) fn()
}
export function useTodoView() {
  return useSyncExternalStore(subscribe,()=>view)
}

export const timeOf=at=>new Date(at).toLocaleTimeString('en-US',{hour:'numeric',minute:'2-digit'})
function dayOf(at) {
  const day=new Date(at)
  for (const [offset,label] of [[0,'today'],[-1,'yesterday'],[1,'tomorrow']]) {
    const ref=new Date()
    ref.setDate(ref.getDate()+offset)
    if (day.toDateString()===ref.toDateString()) return label
  }
  return day.toLocaleDateString('en-US',{month:'short',day:'numeric'})
}
export function stamp(at) {
  return dayOf(at)+' at '+timeOf(at)
}
export function timing(job) {
  if (job.minutes?.length>1) return job.minutes.length+' times a day'
  const label={daily:'Daily',weekdays:'Weekdays',once:'Once'}[job.call.timing]
  return label+' at '+timeOf(job.due)
}
export function compactNext(job) {
  if (job.paused) return 'Paused'
  const day=dayOf(job.due)
  return job.minutes?.length>1 && day==='today' ? 'next '+timeOf(job.due) : day
}
export function nextRun(job,short=false) {
  if (job.paused) return 'Paused'
  return (short?'next run ':'Next run ')+(short && !(job.minutes?.length>1)?dayOf(job.due):stamp(job.due))
}
