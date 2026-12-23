import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { AgentAvatar } from '@app/AgentMark'
import { Icon } from '@app/Icon'
import { GENI_SOURCE_LIMIT } from '@shared/geni'
import { Mark } from './Inbox'
import { Sheet, Tool, plan } from './Calendar'
import { names } from './fixtures/agenda'
import { matchSources, preparation, prepareBrief, sourceDirectory } from './fixtures/meetings.mjs'
import './meeting-sources.css'

export const sourceCount=n=>n+' source'+(n===1?'':'s')

function Badge({item}) {
  if (!item.profile) return <Icon name="paperclip" size={16}/>
  if (item.service) return <Mark agent={item}/>
  return <AgentAvatar runner={item.profile.runner} name={item.profile.agent}/>
}

function SourceRow({item,selected,disabled,onChoose,single}) {
  const {name,detail,profile,available}=item
  const label=available?[profile.agent,detail].join(' · '):profile.name+' · Profile unavailable'
  return <button type="button" className="source-option" role={single?undefined:'checkbox'}
    aria-checked={single?undefined:selected} aria-label={single?'Check with '+name:name}
    aria-description={label} title={name+' · '+label+' · '+profile.host} data-key={item.key}
    disabled={disabled || !available} onClick={()=>onChoose(item.key)}>
    <Badge item={item}/>
    <span className="source-title"><strong>{name}</strong><small>{label}</small></span>
    {single?<Icon name="arrowRight" size={15}/>:<span className="source-tick">
      <Icon name={selected?'check':'plus'} size={14}/>
    </span>}
  </button>
}

// The excerpt is resolved only for a selected result. A mailbox represents
// a profile-bound agent. Individual messages aren't offered as more agents.
function SelectedSource({item,row,state,live,remove}) {
  const existing=live?.references.find(ref=>ref.key===item.key)
  const excerpt=item.available && (existing?.text || prepareBrief(row.id,item.key,state.work).summary)
  return <li data-key={item.key}>
    <div className="selected-name">
      <Badge item={item}/>
      <strong title={item.name}>{item.name}</strong>
      <Tool icon="close" label={'Remove '+item.name} onClick={remove}/>
    </div>
    {item.available && <small>{item.profile.agent} · {item.detail}</small>}
    <p>{excerpt || 'This source is no longer available. Remove it to continue.'}</p>
  </li>
}

export function SourcesSheet({row,state,close,done,live,initialFilter='All',single=false}) {
  const prep=preparation(row.id,state.work)
  const [version]=useState(row.version)
  const [keys,setKeys]=useState(()=>live?live.references.map(ref=>ref.key):prep.keys)
  const [term,search]=useState('')
  const [filter,setFilter]=useState(initialFilter)
  const [review,setReview]=useState(false)
  const [busy,setBusy]=useState(false)
  const [problem,setProblem]=useState('')
  const input=useRef()
  const list=useRef()
  const results=useRef()
  const selection=useRef()
  const directory=useMemo(()=>sourceDirectory(row.id,state),[row.id,state])
  const options=matchSources(directory,filter,term)
  const items=new Map(directory.map(item=>[item.key,item]))
  const chosen=keys.map(key=>items.get(key) || {key,name:'Unavailable source',available:false})
  const unavailable=chosen.some(item=>!item.available)
  const slots=GENI_SOURCE_LIMIT-chosen.filter(item=>item.sessionId).length
  const stale=row.version!==version
  const grouped=filter==='All' && !term.trim()
  const suggested=grouped?options.filter(item=>single?keys.includes(item.key):item.rank>=0):[]
  const others=options.filter(item=>!suggested.includes(item))
  const title=single?'Check with an agent':live?'Live sources':'Meeting sources'
  const commit=live?'Use selected sources':prep.ready?'Update brief':'Prepare brief'

  useLayoutEffect(()=>{
    if (!review && !matchMedia('(max-width: 650px)').matches) input.current?.focus({preventScroll:true})
  },[review])
  useLayoutEffect(()=>{if (list.current) list.current.scrollTop=0},[filter,term])
  useLayoutEffect(()=>{
    if (keys.length>selection.current && results.current) results.current.scrollTop=results.current.scrollHeight
    selection.current=keys.length
  },[keys])

  function change(next) {
    setProblem('')
    setKeys(next)
  }
  function choose(key) {
    if (single) return done(key)
    change(keys.includes(key)?keys.filter(id=>id!==key):[...keys,key])
  }
  function keyboard(e) {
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
        list.current?.querySelector('.source-option:enabled')?.click()
        if (!single) input.current?.select()
      }
      else list.current?.querySelector('.source-option:enabled')?.focus()
    }
    if (e.key!=='ArrowDown' && e.key!=='ArrowUp') return
    const buttons=Array.from(list.current.querySelectorAll('.source-option:enabled'))
    const index=buttons.indexOf(e.target)
    if (index<0 && e.target!==input.current) return
    e.preventDefault()
    if (e.key==='ArrowUp' && index===0) return input.current.focus()
    const next=index<0 && e.key==='ArrowUp'?buttons.length-1:index+(e.key==='ArrowDown'?1:-1)
    buttons[next]?.focus()
  }
  async function update() {
    if (busy || stale || unavailable || slots<0) return
    setBusy(true)
    try {
      if (live) return done(keys)
      await plan({op:'sources',id:row.id,version,ids:keys})
      done(keys)
    } catch(error) {setProblem(error.message)}
    finally {setBusy(false)}
  }
  function group(label,rows,bulk) {
    if (!rows.length) return null
    const add=rows.filter(item=>item.available && !keys.includes(item.key) && (slots>0 || !item.sessionId))
    const fits=add.filter(item=>item.sessionId).length<=slots
    return <section aria-label={label}>
      <div className="source-heading">
        <h3>{label}</h3>
        {!single && bulk && fits && !!add.length && <button type="button" className="link"
          aria-label={'Add all from '+label} onClick={()=>change([...keys,...add.map(item=>item.key)])}>Add all</button>}
      </div>
      {rows.map(item=><SourceRow key={item.key} item={item} selected={keys.includes(item.key)}
        onChoose={choose} single={single} disabled={!single && slots<=0 && !!item.sessionId && !keys.includes(item.key)}/>)}
    </section>
  }
  const error=stale?'Meeting changed on another device. Reopen sources to see the latest selection.':
    unavailable?'Remove unavailable sources before continuing.':problem
  return <Sheet {...{title,close}} className={'source-picker'+(single?' single':'')+(review?' reviewing':'')}
    subtitle={<small className="source-meeting"><i className="cal-dot" data-provider={row.calendar}/>{names[row.calendar]} · {row.title}</small>}
    action={!single && <button type="button" className="source-switch link" onClick={()=>setReview(!review)}>
      {review?'Browse':'Selected ('+keys.length+')'}</button>}>
    <div className="picker-columns">
      <div className="source-browse" onKeyDown={keyboard}>
        <div className="source-find">
          <Icon name="search" size={16}/>
          <input aria-label="Search sources" type="text" ref={input} placeholder="Search agents, projects or email"
            value={term} onChange={e=>search(e.target.value)}/>
          {term && <Tool label="Clear search" icon="close" onClick={()=>{search('');input.current.focus()}}/>}
        </div>
        <div className="source-filters" role="group" aria-label="Source type">
          {['All','Coding','Email','Other'].filter(type=>type==='All' || directory.some(item=>item.category===type)).map(type=>
            <button type="button" key={type} data-category={type} aria-pressed={filter===type}
              onClick={()=>setFilter(type)}>{type==='Other'?'Slack & Jira':type}</button>)}
        </div>
        <div className="source-results" ref={list}>
          {group(single?'In this call':'Suggested',suggested,true)}
          {group(term.trim()?'Search results':filter!=='All'?filter==='Other'?'Apps':filter+' agents':
            suggested.length?'More sources':'Available sources',others,!grouped)}
          {!options.length && <div className="source-empty">
            <strong>No matching sources</strong>
            <button type="button" className="link" onClick={()=>{setFilter('All');search('');input.current.focus()}}>Show all sources</button>
          </div>}
        </div>
      </div>
      {!single && <section className="source-selected" aria-label="Selected sources">
        <div className="source-heading">
          <h3 aria-live="polite">Selected <span>{keys.length}</span></h3>
          {!!keys.length && <button type="button" className="link" onClick={()=>change([])}>Clear all</button>}
        </div>
        {keys.length?<ul ref={results}>
          {chosen.map(item=><SelectedSource key={item.key} {...{item,row,state,live}} remove={()=>choose(item.key)}/>)}
        </ul>:<div className="source-empty">
          <Icon name="paperclip" size={21}/><strong>{live?'Transcript only':'Invitation only'}</strong>
          <p>Add an agent to see the summary Geni can use.</p>
        </div>}
      </section>}
    </div>
    {error?<p role="alert">{error}</p>:!single && slots<=0 && <p role="status">Limit of {GENI_SOURCE_LIMIT} coding sessions reached. Other sources are still available.</p>}
    <footer>
      <small>{single?'Only the next question goes to this agent.':live?'Only for this call. Agents never see the transcript.':
        'Geni uses these summaries only for this meeting.'}</small>
      <button type="button" onClick={close}>Cancel</button>
      {!single && <button type="button" className="primary" onClick={update} disabled={stale || unavailable || busy || slots<0}>
        {busy?'Saving…':commit}</button>}
    </footer>
  </Sheet>
}
