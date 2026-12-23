import { Fragment, useCallback, useId, useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from 'react'
import { taskFilters } from '@shared/schedules'
import type { TaskFilter } from '@shared/work'
import { taskTags, taskListReducer, taskListState, taskSearch, taskSections, taskStatuses, type TaskFeed, type TaskRow, type TaskListAction } from '@shared/task-list'
import { keptAnswer, keepAnswer, useKeptState } from './kept'
import { Icon } from './Icon'
import { Menu, type MenuItem } from './Menu'
import './task-list.css'

// Keep the device browser, task feed and conversation scroll independent.
const initialList = taskListState()
let scrollPosition: {scope:string;top:number} | undefined

export function useTaskFilters(feed:TaskFeed<ReactNode>) {
  const [state,update] = useKeptState('task-list:'+ (feed.context ?? ''),initialList)
  const dispatch = useCallback((action:TaskListAction)=>update(previous=>taskListReducer(previous,action)),[update])
  // Apply a navigation request once. Returning from Agents remounts
  // this list and must keep both the search and the selected filters.
  useLayoutEffect(() => {
    const key = 'task-list-route:' + (feed.context ?? '')
    const destination = feed.destination ?? feed.tab
    if (keptAnswer(key) === destination) return
    keepAnswer(key,destination)
    if (destination) dispatch({type:'tab',tab:feed.tab ?? 'All'})
  },[feed.context,feed.tab,feed.destination,dispatch])
  return {state,dispatch}
}

export function TaskList({feed,rows,filters:control,composer,notice,reveal}: {
  feed:TaskFeed<ReactNode>
  rows:TaskRow<ReactNode>[]
  filters:ReturnType<typeof useTaskFilters>
  reveal?:{id:string}
  composer:ReactNode
  notice?:ReactNode
}) {
  const {state,dispatch} = control
  const {tab,status,query,searching} = state
  const input = useRef<HTMLInputElement>(null)
  const searchButton = useRef<HTMLButtonElement>(null)
  const id = useId()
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
  const tags = taskTags(items)
  const narrowed = !!status || !!state.device || !!state.project
  const {sections,emptyText} = taskSections(items,state)
  const filters = taskStatuses[tab]
  const searchLabel = taskSearch[tab]
  const choices:MenuItem[] = [undefined,...filters].map(value => ({
    label:value ?? 'All statuses',checked:status===value,onSelect:()=>dispatch({type:'status',status:value})
  }))
  const activeTags:ReactNode[] = []
  if (tab === 'All') for (const tag of ['device','project'] as const) {
    const options = tag === 'device' ? tags.devices : tags.projects
    if (!options.length && !state[tag]) continue
    const clear = () => dispatch({type:'tag',tag})
    choices.push('divider',{heading:tag === 'device' ? 'Device' : 'Project'},
      {label:tag === 'device' ? 'All devices' : 'All projects',checked:!state[tag],onSelect:clear},
      ...options.map(({id,name})=>({label:name,checked:state[tag]===id,onSelect:()=>dispatch({type:'tag',tag,value:id})})))
    if (state[tag]) {
      const name = options.find(o=>o.id===state[tag])?.name ?? 'Unavailable '+tag
      activeTags.push(<button type="button" className="task-filter-active small" key={tag} aria-label={'Clear '+tag+' · '+name}
        onClick={clear}><span>{name}</span><Icon name="close" size={12}/></button>)
    }
  }
  // Animate movement in the list's own coordinate space. Scrolling, typing a
  // query or changing scopes must not make rows float across the viewport.
  const list = useRef<HTMLDivElement>(null)
  const last = useRef<{scope:string; positions:Map<string,number>} | undefined>(undefined)
  const scope = JSON.stringify([tab,status,query,state.device,state.project,state.folded])
  const order = JSON.stringify(sections.flatMap(group=>group.closed ? [] : group.items.map(item=>item.id)))
  useLayoutEffect(()=>{
    const box = list.current
    if (!box) return
    const previous = last.current
    const positions = new Map<string,number>()
    const moves: [HTMLElement,number][] = []
    const animate = previous?.scope===scope && !matchMedia('(prefers-reduced-motion: reduce)').matches
    for (const row of box.querySelectorAll<HTMLElement>('[data-feed-key]')) {
      if (!row.offsetHeight) continue
      const key = row.dataset.feedKey!
      const y = row.offsetTop
      positions.set(key,y)
      const before = previous?.positions.get(key)
      if (animate && before !== undefined && before !== y && Math.abs(y-box.scrollTop)<box.clientHeight*2) {
        moves.push([row,before-y])
      }
    }
    for (const [row,dy] of moves) {
      row.getAnimations().forEach(animation=>animation.cancel())
      row.animate([{transform:'translateY('+dy+'px)'},{transform:'translateY(0)'}],
        {duration:240,easing:'cubic-bezier(.2,.76,.24,1)'})
    }
    last.current = {scope,positions}
  },[order,scope])
  const scrollScope = JSON.stringify([feed.context,tab,status,query,state.device,state.project])
  useLayoutEffect(()=>{
    const scroller = list.current
    if (!scroller) return
    scroller.scrollTop = scrollPosition?.scope===scrollScope ? scrollPosition.top : 0
    return ()=>{scrollPosition={scope:scrollScope,top:scroller.scrollTop}}
  },[scrollScope])
  // Reorder without moving the viewport. Scroll only on explicit navigation.
  const located = useRef<typeof reveal>(undefined)
  useLayoutEffect(() => {
    if (!reveal || located.current === reveal) return
    const row = items.find(item=>item.id===reveal.id)
    if (!row) return
    const group = sections.find(section=>section.items.includes(row))
    if (!group) { choose('All'); return }
    if (group.closed) { dispatch({type:'fold',group:group.name,closed:false}); return }
    located.current = reveal
    list.current?.querySelector('[aria-current=true]')?.scrollIntoView({block:'nearest'})
  })
  return <>
    <h1>Tasks</h1>
    <div className="jobs-bar tw-bar">
      <div role="tablist" aria-label="Task views" onKeyDown={move}>
        {taskFilters.map(name => <button type="button" key={name} role="tab" aria-selected={tab===name}
          tabIndex={tab===name ? 0 : -1} onClick={() => choose(name)}>{name}</button>)}
      </div>
      <Menu label={<Icon name="filter" size={17}/>} align="right" ariaLabel="Filter tasks" title="Filter tasks"
        className={'task-filter'+(narrowed?' filtered':'')} items={choices}/>
      <button type="button" aria-label={searching ? 'Close search' : searchLabel} title={searching ? 'Close search' : searchLabel}
        aria-expanded={searching} ref={searchButton} onClick={() => searching ? endSearch() : dispatch({type:'search',open:true})}>
        <Icon name={searching?'close':'search'} size={17}/>
      </button>
    </div>
    {narrowed && <div className="task-facets">{activeTags}{status && <button type="button" className="task-filter-active small" aria-label={'Clear filter · '+status}
      onClick={() => dispatch({type:'status'})}>{status}<Icon name="close" size={13}/></button>}</div>}
    {!searching && tab === 'Scheduled' && <button type="button" className="tw-schedule" onClick={()=>feed.schedule('')}>Schedule a task</button>}
    {searching ? <input type="search" ref={input} className="jobs-search tw-search" placeholder={searchLabel}
      aria-label={searchLabel} value={query} onChange={event => dispatch({type:'query',text:event.target.value})}
      onKeyDown={event => { if (event.key==='Escape') {event.preventDefault();endSearch()} }}/> : tab==='All' && composer}
    <div className="task-feed-scroll tw-scroll-list" ref={list}>
    {tab==='All' && notice}
    {sections[0]?.name==='Recent runs' && !query.trim() && !narrowed && <p className="jobs-empty">{emptyText}</p>}
    {sections.map(({name,items,closed}) => {
      const panel = id+'-'+name.replace(' ','-')
      return <section key={name} className="todo-group task-section" aria-label={name} data-group={name}>
        {name==='Recent runs' && <h3 className="tw-heading">{name}</h3>}
        {tab==='All' && <h3><button className="tw-heading" type="button" aria-controls={panel} aria-expanded={!closed}
          onClick={() => dispatch({type:'fold',group:name,closed:!closed})}>
          {name}<span className="task-count"> · {items.length}</span><Icon name="chevron" size={13}/>
        </button></h3>}
        <div id={panel} hidden={closed} className={name==='Scheduled'?'jobs-list':'task-rows tw-rows'}
          role="list" aria-label={name==='Scheduled'?'Scheduled jobs':name}>
          {items.map(row => tab==='All'
            ? <div className="task-feed-row tw-item" key={row.id} data-feed-key={row.id}>{row.content}</div>
            : <Fragment key={row.id}>{row.content}</Fragment>)}
        </div>
      </section>
    })}
    {!sections.length && (!query.trim() && !narrowed && feed.empty?.[tab] || <p className="jobs-empty" role="status">{emptyText}</p>)}
    </div>
    {feed.overlays}
  </>
}
