import { useEffect, useState } from 'react'
import { taskAssignment } from '@shared/task-list'
import type { TodoItem } from '@shared/todo'
import { linkSource, linkedTodo, taskLinks, type WorkRef } from '@shared/work'
import { Icon } from './Icon'
import { useGeni } from './geni/desktop'

export function useOpenSource() {
  const { view, nav, client, openTask } = useGeni()
  return (source: WorkRef) => {
    if (!view || !linkSource(view, source)) return
    client.home()
    if (source.kind === 'session') return openTask(source.id)
    if (source.kind === 'meeting') return nav.follow({page:'meeting',event:source.id})
    if (source.kind === 'run') return client.push({page:'report',id:source.id})
    if (source.kind === 'inbox') {
      const item = view.work?.inbox.find(row => row.id === source.id)
      if (item) nav.follow({page:'inbox',member:item.member,thread:item.id})
    }
  }
}

export function LinkTask({source, create=true}: {source: WorkRef; create?: boolean}) {
  const {view, state, client, nav} = useGeni()
  const [choose,setChoose] = useState(false)
  const [query,setQuery] = useState('')
  useEffect(() => {setChoose(false); setQuery('')},[view?.context,source.kind,source.id])
  if (!view?.work) return null
  const task = linkedTodo(view,source)
  const record = linkSource(view,source)
  if (!record) return null
  const ticket = task?.text.match(/\b[A-Z][A-Z0-9_]*-\d+\b/)?.[0]
  if (task) return <button className="small" type="button" title={task.text} onClick={() => {
    client.home()
    if (!task.workId && task.task) return nav.follow({page:'tasks',workId:task.task})
    nav.follow({page:'tasks',workId:task.workId})
  }}>View task{ticket ? ' · '+ticket : ''}</button>
  const link = async (item?: TodoItem) => {
    const result = await client.change({op:'link-work',source,version:record.version,
      todo:item ? {line:item.line,text:item.text} : undefined},view.epoch,true)
    if (result) setChoose(false)
  }
  const candidates = view.todos.filter(item => !item.done && (source.kind !== 'session' || !taskAssignment(item,view.work?.links)))
  const available = candidates.filter(item => item.text.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()))
  const off = state.busy || state.offline || view.paused
  return <>
    {create && <button type="button" disabled={off} className="small" onClick={() => void link()}>{source.kind === 'followup' ? 'Add to Tasks' : 'Make task'}</button>}
    {candidates.length>0 && <button type="button" className="small" disabled={off} aria-expanded={choose}
      onClick={() => setChoose(!choose)}>Link to task</button>}
    {choose && <div className="inbox-link-menu" role="group" aria-label="Link to a task" onKeyDown={e => {
      if (e.key === 'Escape') {e.preventDefault();e.stopPropagation();setChoose(false)}
    }}>
      <input type="search" autoFocus aria-label="Search tasks" placeholder="Search tasks" value={query} onChange={e => setQuery(e.target.value)}/>
      {available.slice(0,30).map(item => <button type="button" className="small" key={item.line} disabled={off}
        onClick={() => void link(item)}>{item.text}</button>)}
      {!available.length && <small>No open tasks match.</small>}
    </div>}
  </>
}

export function TaskSources({item}: {item:TodoItem}) {
  const {view,client,nav} = useGeni()
  const open = useOpenSource()
  const [expanded,setExpanded] = useState(false)
  const key = item.workId || item.task
  const selected = nav.work?.page === 'tasks' && !!key && nav.work.workId === key
  useEffect(() => { if (selected) setExpanded(true) },[selected,nav.work])
  const links = view && taskLinks(view,item)
  if (!view || !links?.length || !item.workId && links.length === 1) return null
  return <div className="work-related">
    <button type="button" className="link" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      <Icon name="link" size={13}/>{links.length} {links.length === 1 ? 'source' : 'sources'}<Icon name="chevron" size={12}/>
    </button>
    {expanded && links.map(source => {
      const record = linkSource(view,source)
      if (!record) return null
      return <div className="work-source" key={source.kind + source.id}>
        <button type="button" onClick={() => open(source)}><small>{record.label}</small><span>{record.title}</span></button>
        {item.workId && view.work?.links.some(l => l.workId === item.workId && l.id === source.id && l.kind === source.kind) &&
          <button type="button" className="link" title="Remove link only" onClick={() => void client.change({op:'unlink-work',
            source:{id:source.id,kind:source.kind},workId:item.workId!})}>Unlink</button>}
      </div>
    })}
  </div>
}
