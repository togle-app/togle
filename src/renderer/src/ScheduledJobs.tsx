import { useEffect, useRef, useState } from 'react'
import { geniDate, geniJobTitle, geniWorkerName } from '@shared/geni'
import { DateTime } from './geni/Work'
import { useGeni } from './geni/desktop'

/** Keep the scheduler's job ids and versions separate from editable to-do lines. */
export function ScheduledJobs() {
  const {client, view, state, open} = useGeni()
  const [confirm, setConfirm] = useState('')
  const [edit, setEdit] = useState<{key:string; when:number}>()
  const section = useRef<HTMLElement>(null)
  const focused = client.page.page === 'calls'
  useEffect(() => {
    if (focused) section.current?.scrollIntoView({block:'nearest'})
  }, [focused, view?.context])
  if (!view?.enabled || view.setup?.locked || view.setup?.unreadable || state.offline) return null
  const jobs = view.schedules.filter(j => !j.finished).sort((a,b)=>a.due-b.due)
  const disabled = state.busy || view.paused || !view.connection.available
  return <section ref={section} className="todo-group" aria-label="Scheduled jobs">
    <div className="todo-list-head">
      <h3 className="tasks-label">Scheduled jobs</h3>
      <div className="job-actions">
        {view.checks && <button className="link" disabled={disabled} onClick={() => client.push({page:'checks'})}>
          {view.checks.frequency === 'off' ? 'To-do checks' : 'To-do checks · ' + view.checks.frequency}
          {view.checks.queued.length > 0 ? ' · ' + view.checks.queued.length + ' queued' : ''}
        </button>}
        <button className="small" disabled={disabled} onClick={() => void client.run('/schedule-agent')}>+ Schedule job</button>
      </div>
    </div>
    {view.paused && <small>Scheduled jobs are on hold while the assistant is paused.</small>}
    {!jobs.length && focused && <small>No scheduled jobs. Choose a time to run once or every weekday.</small>}
    {jobs.map(job => {
      const worker = view.workers.find(w => w.id === job.call.target)
      const change = async (action:'pause'|'resume'|'remove') => {
        if (await client.change({op:'schedule',id:job.id,version:job.version,action},view.epoch)) setConfirm('')
      }
      const report = view.runs.find(r => r.id === job.last?.run)
      const key = job.id + '/' + job.version
      return <div className="todo-row" key={key}>
        <span className="todo-grow">
          <b>{geniJobTitle(job.call)}</b>
          <small>{job.paused ? 'Paused' : job.call.timing === 'weekdays' ? 'Weekdays' : 'Once'} · {geniDate(job.due,view.zone)} · {worker ? geniWorkerName(worker) : job.call.target === 'auto' ? 'Automatic' : 'Worker unavailable'}</small>
          {job.last && <small>Last run · {job.last.status} · {job.last.detail}</small>}
        </span>
        {report && <button className="link" onClick={() => client.push({page:'report',id:report.id})}>Result</button>}
        <button className="small" disabled={disabled} onClick={() => {
          if (job.call.team) { setConfirm(''); setEdit({key,when:job.due}) }
          else client.reschedule(job)
        }}>Edit</button>
        <button className="small" disabled={state.busy || job.paused && disabled} onClick={() => void change(job.paused?'resume':'pause')}>{job.paused?'Resume':'Pause'}</button>
        {confirm === key ? <><button className="small" onClick={() => setConfirm('')}>Keep</button>
          <button className="small" disabled={state.busy} onClick={() => void change('remove')}>Confirm removal</button></> :
          <button className="link" disabled={state.busy} onClick={() => { setEdit(undefined); setConfirm(key) }}>Remove</button>}
        {edit?.key === key && job.call.team && <div className="job-actions">
          <DateTime at={edit.when} onChange={when=>setEdit({key,when})} />
          <button className="link" onClick={()=>setEdit(undefined)}>Cancel</button>
          <button className="small" disabled={disabled || !(edit.when > view.now)} onClick={async () => {
            if (job.call.team && await client.change({op:'team-schedule', id:job.call.team.id, when:edit.when,
              edit:{id:job.id,version:job.version}},view.epoch)) setEdit(undefined)
          }}>Save weekday time</button>
        </div>}
      </div>
    })}
    {!!view.runs.length && <details className="todo-history">
      <summary>Recent runs</summary>
      {view.runs.map(run => <div className="todo-row" key={run.id}>
        <span className="todo-grow"><b>{run.title}</b><small>{run.agent} · {run.status} · {geniDate(run.at,view.zone)}</small></span>
        <button className="link" onClick={() => client.push({page:'report',id:run.id})}>View result</button>
      </div>)}
    </details>}
    {!open && (state.error || state.notice) && <small role={state.error ? 'alert' : 'status'}>{state.error || state.notice}</small>}
  </section>
}
