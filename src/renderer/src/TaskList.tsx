import { Fragment, useId, useLayoutEffect, useReducer, useRef, type KeyboardEvent, type ReactNode } from 'react'
import { taskFilters } from '@shared/schedules'
import type { TaskFilter } from '@shared/work'
import { taskListReducer, taskListState, taskSearch, taskSections, taskStatuses, type TaskFeed, type TaskRow } from '@shared/task-list'
import { Icon } from './Icon'
import { Menu } from './Menu'
import './task-list.css'

export function TaskList({feed,rows,composer,tools,notice,added}: {
  feed:TaskFeed<ReactNode>
  rows:TaskRow<ReactNode>[]
  composer:ReactNode
  tools?:ReactNode
  notice?:ReactNode
  added:number
}) {
  const [state,dispatch] = useReducer(taskListReducer,undefined,() => taskListState(feed.tab))
  const {tab,status,query,searching} = state
  const input = useRef<HTMLInputElement>(null)
  const searchButton = useRef<HTMLButtonElement>(null)
  const id = useId()
  useLayoutEffect(() => {
    dispatch({type:'tab',tab:feed.tab ?? 'All'})
  },[feed.tab,feed.destination,feed.context])
  useLayoutEffect(() => {
    if (added) dispatch({type:'tab',tab:'All'})
  },[added])
  useLayoutEffect(() => { if (searching) input.current?.focus() },[searching])
  function choose(next:TaskFilter) {
    dispatch({type:'tab',tab:next})
    feed.changeTab?.(next)
  }
  function move(event:KeyboardEvent<HTMLDivElement>) {
    if (!['ArrowLeft','ArrowRight','Home','End'].includes(event.key)) return
    event.preventDefault()
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? taskFilters.length-1 :
      (taskFilters.indexOf(tab)+(event.key === 'ArrowLeft' ? -1 : 1)+taskFilters.length)%taskFilters.length
    choose(taskFilters[next])
    ;(event.currentTarget.children[next] as HTMLButtonElement).focus()
  }
  function endSearch() {
    dispatch({type:'search',open:false})
    searchButton.current?.focus()
  }
  const items = [...rows,...feed.rows]
  const {sections,emptyText} = taskSections(items,state)
  const filters = taskStatuses[tab]
  const searchLabel = taskSearch[tab]
  return <>
    <header className="todo-head">
      <h2>Tasks</h2>
      {tab === 'All' && !searching && !status && tools}
      {tab === 'Scheduled' && <button type="button" className="quiet-action" onClick={() => feed.schedule('')}>Schedule a task</button>}
    </header>
    <div className="jobs-bar">
      <div role="tablist" aria-label="Task views" onKeyDown={move}>
        {taskFilters.map(name => <button type="button" key={name} role="tab" aria-selected={tab===name}
          tabIndex={tab===name ? 0 : -1} onClick={() => choose(name)}>{name}</button>)}
      </div>
      <Menu label={<Icon name="filter" size={17}/>} align="right" ariaLabel="Filter tasks" title="Filter tasks"
        className={'task-filter'+(status?' filtered':'')}
        items={([undefined,...filters]).map(value => ({
          label:value ?? 'All statuses',checked:status===value,onSelect:()=>dispatch({type:'status',status:value})
        }))}/>
      <button type="button" aria-label={searching ? 'Close search' : searchLabel} title={searching ? 'Close search' : searchLabel}
        aria-expanded={searching} ref={searchButton} onClick={() => searching ? endSearch() : dispatch({type:'search',open:true})}>
        <Icon name={searching?'close':'search'} size={17}/>
      </button>
    </div>
    {status && <button type="button" className="task-filter-active small" aria-label={'Clear filter · '+status}
      onClick={() => dispatch({type:'status'})}>{status}<Icon name="close" size={13}/></button>}
    {searching ? <input type="search" ref={input} className="jobs-search" placeholder={searchLabel}
      aria-label={searchLabel} value={query} onChange={event => dispatch({type:'query',text:event.target.value})}
      onKeyDown={event => { if (event.key==='Escape') {event.preventDefault();endSearch()} }}/> : tab==='All' && composer}
    {tab==='All' && notice}
    {sections.map(({name,items,closed}) => {
      const panel = id+'-'+name.replace(' ','-')
      return <section key={name} className="todo-group task-section" aria-label={name} data-group={name}>
        {tab==='All' && <h3><button type="button" aria-controls={panel} aria-expanded={!closed}
          onClick={() => dispatch({type:'fold',group:name,closed:!closed})}>
          {name}<span className="task-count"> · {items.length}</span><Icon name="chevron" size={13}/>
        </button></h3>}
        <div id={panel} hidden={closed} className={name==='Scheduled'?'jobs-list':'task-rows'}
          role="list" aria-label={name==='Scheduled'?'Scheduled jobs':name}>
          {items.map(row => <Fragment key={row.id}>{row.content}</Fragment>)}
        </div>
      </section>
    })}
    {!sections.length && (!query.trim() && !status && feed.empty?.[tab] || <p className="jobs-empty" role="status">{emptyText}</p>)}
    {feed.overlays}
  </>
}
