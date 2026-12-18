import { useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { AgentAvatar } from './AgentMark'
import { Icon } from './Icon'
import { GENI_SOURCE_LIMIT, type GeniEvent, type GeniSnapshot } from '@shared/geni'
import { asTargets, filterSources, meetingSources, sourceEdit, sourceIds, sourceLabel, sourceLimit,
  type MeetingSource, type SourceFilter } from '@shared/meeting-sources'
import { calendarLabel } from '@shared/calendar'
import { Sheet, Tool } from './Calendar'
import { useGeni } from './geni/desktop'
import './meeting-sources.css'

function Badge({item,view}:{item:MeetingSource;view:GeniSnapshot}) {
  const session = item.kind==='coding' && view.sessions.find(s=>s.id===item.id)
  return session ? <AgentAvatar runner={session.runner} name={session.agent}/> :
    <Icon name={item.kind==='coding'?'paperclip':item.kind} size={16}/>
}

export function SourcesSheet({row,close,done,live=false,initialFilter='all',initialSearch='',checkWith}:{
  row?:GeniEvent;close:()=>void;done:(sources:MeetingSource[])=>void;live?:boolean
  initialFilter?:SourceFilter;initialSearch?:string;checkWith?:(item:MeetingSource)=>void
}) {
  const {state,client,view} = useGeni()
  const single = !!checkWith
  const [version]=useState(row?.version)
  const [keys,setKeys]=useState(()=>live?(client.callSources() ?? []).map(s=>s.id):sourceIds(row))
  const [term,search]=useState(initialSearch)
  const [filter,setFilter]=useState(initialFilter)
  const [review,setReview]=useState(false)
  const [problem,setProblem]=useState('')
  const input=useRef<HTMLInputElement>(null)
  const list=useRef<HTMLDivElement>(null)
  const results=useRef<HTMLUListElement>(null)
  const selection=useRef(keys.length)
  const directory=meetingSources(view!,row).filter(s=>!single || s.canAsk)
  const [original]=useState(()=>new Map(directory.map(s=>[s.id,s.version])))
  const options=filterSources(directory,filter,term,row?.title)
  const items=new Map(directory.map(item=>[item.id,item]))
  const chosen=keys.flatMap(key=>items.get(key) ?? [])
  const unavailable=chosen.length!==keys.length
  const slots=GENI_SOURCE_LIMIT-chosen.filter(item=>item.kind==='coding').length
  const stale=row?.version!==version || chosen.some(s=>original.has(s.id) && original.get(s.id)!==s.version)
  const grouped=filter==='all' && !term.trim()
  const suggested=grouped?options.filter(item=>single?keys.includes(item.id):
    !!row?.title.toLowerCase().split(/\s+/).some(w=>w.length>3 && (item.title+' '+item.summary).toLowerCase().includes(w))):[]
  const others=options.filter(item=>!suggested.includes(item))
  const title=single?'Check with an agent':live?(state.after?'Follow-up sources':'Live sources'):'Meeting sources'
  const commit=live?'Use selected sources':row?.brief?'Update brief':'Prepare brief'
  const busy=state.busy || !!state.pending
  function change(next:string[]) {setProblem('');setKeys(next)}
  function choose(key:string) {
    if (checkWith) {const item=items.get(key); if (item) checkWith(item); return}
    change(keys.includes(key)?keys.filter(id=>id!==key):[...keys,key])
  }
  useLayoutEffect(()=>{
    if (!review && !matchMedia('(max-width: 650px)').matches) input.current?.focus({preventScroll:true})
  },[review])
  useLayoutEffect(()=>{if (list.current) list.current.scrollTop=0},[filter,term])
  useLayoutEffect(()=>{
    if (keys.length>selection.current && results.current) results.current.scrollTop=results.current.scrollHeight
    selection.current=keys.length
  },[keys])

  function keyboard(e:KeyboardEvent) {
    if (e.nativeEvent.isComposing) return
    if (e.key==='Escape' && term) {
      e.preventDefault()
      search('')
      input.current?.focus()
    }
    if (e.key==='/' && e.target!==input.current) {
      e.preventDefault()
      input.current?.focus()
    }
    if (e.key==='Enter' && e.target===input.current && term.trim()) {
      e.preventDefault()
      if (options.length===1) {
        list.current?.querySelector<HTMLButtonElement>('.source-option:enabled')?.click()
        if (!single) input.current?.select()
      }
      else list.current?.querySelector<HTMLButtonElement>('.source-option:enabled')?.focus()
    }
    if (e.key!=='ArrowDown' && e.key!=='ArrowUp') return
    const buttons=Array.from(list.current!.querySelectorAll<HTMLButtonElement>('.source-option:enabled'))
    const index=buttons.indexOf(e.target as HTMLButtonElement)
    if (index<0 && e.target!==input.current) return
    e.preventDefault()
    if (e.key==='ArrowUp' && index===0) return input.current?.focus()
    const next=index<0 && e.key==='ArrowUp'?buttons.length-1:index+(e.key==='ArrowDown'?1:-1)
    buttons[next]?.focus()
  }
  async function update() {
    if (busy || stale || unavailable || sourceLimit(chosen)) return
    if (!live && row && !await client.change(sourceEdit(row,chosen),view!.epoch,true)) {
      setProblem(client.get().error || 'Reopen the meeting and try again.')
      return
    }
    if (live) client.selectCallSources(asTargets(chosen))
    done(chosen)
  }
  function group(label:string,rows:MeetingSource[],bulk:boolean) {
    if (!rows.length) return null
    const add=rows.filter(item=>!keys.includes(item.id))
    return <section aria-label={label}>
      <div className="source-heading">
        <h3>{label}</h3>
        {!single && bulk && !sourceLimit([...chosen,...add]) && !!add.length && <button type="button" className="link"
          aria-label={'Add all from '+label} onClick={()=>change([...keys,...add.map(item=>item.id)])}>Add all</button>}
      </div>
      {rows.map(item=>{
        const selected=keys.includes(item.id)
        return <button key={item.id} type="button" className="source-option" role={single?undefined:'checkbox'}
          aria-checked={single?undefined:selected} aria-label={single?'Check with '+item.title:item.title}
          aria-description={item.detail} title={item.title+' · '+item.detail} data-key={item.id}
          disabled={!single && !selected && !!sourceLimit([...chosen,item])} onClick={()=>choose(item.id)}>
          <Badge item={item} view={view!}/>
          <span className="source-title"><strong>{item.title}</strong><small>{item.detail}</small></span>
          {single?<Icon name="arrowRight" size={15}/>:<span className="source-tick"><Icon name={selected?'check':'plus'} size={14}/></span>}
        </button>
      })}
    </section>
  }
  const error=stale?'The meeting or an agent changed. Reopen sources to review the current summaries.':
    unavailable?'Remove unavailable sources before continuing.':sourceLimit(chosen) || problem
  return <Sheet {...{title,close}} className={'source-picker'+(single?' single':'')+(review?' reviewing':'')}
    subtitle={<small className="source-meeting"><i className="cal-dot" data-provider={row?.calendar}/>{row ? calendarLabel(row.calendar)+' · '+row.title:'Current call'}</small>}
    action={!single && <button type="button" className="source-switch link" onClick={()=>setReview(!review)}>
      {review?'Browse':'Selected ('+keys.length+')'}</button>}>
    <div className="picker-columns">
      <div className="source-browse" onKeyDown={keyboard}>
        <div className="source-find">
          <Icon name="search" size={16}/>
          <input aria-label="Search sources" type="text" ref={input} placeholder="Search agents, projects or email"
            value={term} onChange={e=>search(e.target.value)}/>
          {term && <Tool label="Clear search" icon="close" onClick={()=>{search('');input.current?.focus()}}/>}
        </div>
        <div className="source-filters" role="group" aria-label="Source type">
          {(['all','coding','email','slack','jira','github'] as SourceFilter[]).filter(type=>type==='all' || directory.some(item=>item.kind===type)).map(type=>
            <button type="button" key={type} data-category={type} aria-pressed={filter===type}
              onClick={()=>setFilter(type)}>{sourceLabel(type)}</button>)}
        </div>
        <div className="source-results" ref={list}>
          {group(single?'In this call':'Suggested',suggested,true)}
          {group(term.trim()?'Search results':filter!=='all'?sourceLabel(filter)+' agents':
            suggested.length?'More sources':'Available sources',others,!grouped)}
          {!options.length && <div className="source-empty">
            <strong>{directory.length?'No matching sources':single?'No agent is ready for a question':'No available sources'}</strong>
            {!directory.length && <p>{row && row.calendar!=='local'?'Review allowed agent profiles under Calendars.':'Open an agent or run an Inbox check first.'}</p>}
            <button type="button" className="link" onClick={()=>{setFilter('all');search('');input.current?.focus()}}>Show all sources</button>
          </div>}
        </div>
      </div>
      {!single && <section className="source-selected" aria-label="Selected sources">
        <div className="source-heading">
          <h3 aria-live="polite">Selected <span>{keys.length}</span></h3>
          {!!keys.length && <button type="button" className="link" onClick={()=>change([])}>Clear all</button>}
        </div>
        {keys.length?<ul ref={results}>
          {keys.map(key=>{
            const item=items.get(key)
            return <li key={key} data-key={key}><div className="selected-name">
              {item && <Badge item={item} view={view!}/>}
              <strong title={item?.title}>{item?.title ?? 'Unavailable source'}</strong>
              <Tool icon="close" label={'Remove '+(item?.title ?? 'unavailable source')} onClick={()=>choose(key)}/>
            </div><small>{item?.detail}</small><p>{item?.summary || 'Remove this source to continue.'}</p></li>
          })}
        </ul>:<div className="source-empty">
          <Icon name="paperclip" size={21}/><strong>{live?'Transcript only':'Invitation only'}</strong>
          <p>Add an agent to see the summary Geni can use.</p>
        </div>}
      </section>}
    </div>
    {error?<p role="alert">{error}</p>:!single && slots<=0 && <p role="status">Limit of {GENI_SOURCE_LIMIT} coding sessions reached. Other sources are still available.</p>}
    <footer>
      <small>{single?'Only the next question goes to this agent.':live?'Only Geni can use these summaries for this meeting.':
        'Geni uses these summaries only for this meeting.'}</small>
      <button type="button" onClick={close}>Cancel</button>
      {!single && <button type="button" className="primary" onClick={update} disabled={stale || unavailable || busy || slots<0}>
        {busy?'Saving…':commit}</button>}
    </footer>
  </Sheet>
}
