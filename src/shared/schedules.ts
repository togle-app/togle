import { geniJobTitle, geniWorkerName, type GeniSnapshot, type GeniJob } from './geni'
import { localFields } from './geni-logic'
import { memberName } from './work'

export const taskFilters = ['All','Suggested','Scheduled'] as const

/** Jobs run on their managing desktop's wall clock, even for a travelling phone. */
export function scheduleInfo(view: GeniSnapshot, job: GeniJob) {
  const member = view.team?.find(m => job.call.team?.id === m.id)
  const worker = view.workers.find(w => w.id === job.call.target)
  const title = member ? memberName(view,member) : geniJobTitle(job.call)
  const target = worker ? geniWorkerName(worker) : job.call.target === 'auto' ? 'Automatic' : 'Worker unavailable'
  const timeZone = view.zone
  const time = new Date(job.due).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit',timeZone})
  const timing = (job.call.timing === 'weekdays' ? 'Weekdays' : job.call.timing === 'daily' ? 'Daily' : 'Once')+' at '+time
  const difference = Date.parse(localFields(job.due,view.zone).day) - Date.parse(localFields(view.now,view.zone).day)
  const day = difference === 0 ? 'today' : difference === 86400000 ? 'tomorrow' :
    new Date(job.due).toLocaleDateString(undefined,{month:'short',day:'numeric',timeZone})
  const compact = job.finished ? 'Finished' : job.paused ? 'Paused' : job.due <= view.now ? 'Due' : day
  const next = compact === day ? 'next run '+day : compact
  const records = view.runs.filter(run => run.job === job.id ||
    run.id === job.last?.run && !run.job).sort((a,b) => b.at - a.at)
  const latest = records[0]
  const status = latest && ['sending','working','waiting','unknown'].includes(latest.status) ? latest.status : ''
  return {title, timing, target, compact, next, records, member, status,
    search: [title,target,timing,next].join(' ').toLocaleLowerCase()}
}
