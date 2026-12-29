import React,{useEffect,useLayoutEffect,useRef,useState} from 'react'
import {areas,cases,deviceName,kindName,reviewName,findCases,reviewText} from './cases.js'
import {I,Seg,Btn,Choice} from './ui'
import {reviewHTML} from './review-copy.js'
import {decisionBases,decisionTopics,decisionRecords,searchDecisions,decisionsFor,decisionOrigin,pending} from './design-decisions.js'

const sections=[['design','Design'],['cases','Cases'],['research','Research']]
const layouts=[['desk','Desktop','monitor'],['both','Both','both'],['phone','Phone','phone']]
const checks=cases.filter(c=>c.playable).length
const decisions=cases.filter(c=>c.type==='open').length
const record=decisionRecords(cases)
const tones={'Product direction':'direction','Astra proposal':'proposal',[pending]:'pending'}
const count=(n,name)=>n+' '+name+(n===1?'':'s')

function download(notes,html=false,id){
 const file=URL.createObjectURL(new Blob([html?reviewHTML(document,notes,id):reviewText(notes)],{type:(html?'text/html':'text/markdown')+';charset=utf-8'}))
 const a=document.createElement('a')
 a.download=html?'Togle-Astra-review.html':'Togle-Astra-cases.md'
 a.href=file
 document.body.appendChild(a)
 a.click()
 a.remove()
 setTimeout(()=>URL.revokeObjectURL(file),10000)
}

function Path({item}){
 return <>
  <div className="case-instructions"><h3>{item.playable?'Steps to try':item.type==='open'?'Questions to resolve':'What to verify'}</h3>
   <ol>{item.steps.map((step,i)=><li key={i}>{step}</li>)}</ol>
  </div>
  <div className={'case-outcomes '+item.type}>
   <section><h3><I n={item.type==='open'?'info':'checkCircle'} s={16}/>{item.type==='open'?'Until decided':'Expected result'}</h3><p>{item.outcome}</p></section>
   <section><h3><I n={item.playable?'retry':'right'} s={16}/>{item.playable?'Recovery':'Next check'}</h3><p>{item.recovery}</p></section>
  </div>
 </>
}
export function TrialBar({trial,layout,setLayout,restart,returnToCase}){
 const [open,setOpen]=useState(false)
 const [at,advance]=useState(0)
 const instructions=[...trial.steps,trial.outcome]
 const last=at===trial.steps.length
 const button=useRef()
 const bar=useRef()
 useEffect(()=>{
  if(!open)return
  function escape(e){
   if(e.key==='Escape'){e.preventDefault();e.stopPropagation();setOpen(false);button.current?.focus()}
  }
  const outside=e=>{if(!bar.current?.contains(e.target))setOpen(false)}
  window.addEventListener('keydown',escape,true)
  window.addEventListener('pointerdown',outside,true)
  return ()=>{window.removeEventListener('keydown',escape,true);window.removeEventListener('pointerdown',outside,true)}
 },[open])
 return <header className="trial-bar" ref={bar} data-case={trial.id}>
  <div className="row">
   <Btn icon="left" kind="outline" label="Back to cases" onClick={returnToCase}><span>Cases</span></Btn>
   <button ref={button} className="trial-prompt grow" onClick={()=>setOpen(!open)} aria-expanded={open} aria-controls="trial-instructions" title="Steps and expected result">
    <div className="grow"><strong className="ellipsis"><b>{trial.code}</b> {trial.title}</strong>
     <span className="ellipsis" aria-live="polite">{last?'Expected':(at+1)+' of '+trial.steps.length} · {instructions[at]}</span></div><I n={open?'up':'chevron'} s={15}/>
   </button>
   <div className="trial-next row">
    <Btn label="Previous instruction" icon="left" disabled={at===0} onClick={()=>advance(i=>i-1)}/>
    <Btn label="Next instruction" icon="right" disabled={last} onClick={()=>advance(i=>i+1)}/>
   </div>
   <Seg label="Preview device" className="trial-layout" value={layout} options={layouts} set={setLayout}/>
   <Btn icon="retry" label="Restart case" kind="soft" onClick={restart}><span>Restart</span></Btn>
  </div>
  <section className="trial-guide scroller" hidden={!open} id="trial-instructions">
   <h2>{trial.title}</h2><p>{trial.given}</p><Path item={trial}/>
   <div className="row"><small className="grow">Sample data · No real actions</small><Btn kind="outline" onClick={()=>setOpen(false)}>Hide steps</Btn></div>
  </section>
 </header>
}

function Mark({value}){
 if(value==='reviewed')return <span className="case-mark reviewed" aria-label="Reviewed"><I n="check" s={15}/></span>
 if(value==='issue')return <span className="case-mark issue" aria-label="Needs work"><I n="info" s={15}/></span>
 return null
}

function CaseNotes({note,save}){
 return <section className="case-notes">
  <div className="row wrap"><h3 className="grow">Your review</h3>
   <Seg label="Review status" options={Object.entries(reviewName)} value={note.status||'pending'} set={status=>save({status})}/>
  </div>
  <textarea rows="2" maxLength={3000} value={note.text||''} onChange={e=>save({text:e.target.value})} aria-label="Review notes" placeholder="Add a question, decision or issue…"/>
  <small>Changes stay in this tab until reload. Save HTML to continue your review later. Both downloads include all review notes and exclude workspace drafts.</small>
 </section>
}

function Basis({name}){return <span className={'basis '+(tones[name]||'')}>{name}</span>}

function Decision({item,current}){
 const origin=decisionOrigin(item)
 // Leave the decision in the history, so Back returns to this row.
 const leave=()=>history.replaceState(null,'','#cases/rules/'+item.id)
 return <li className={'decision'+(current?' current':'')} data-decision={item.id} tabIndex={-1}>
  <Basis name={item.basis}/>
  <div><h3>{item.rule}</h3>
   <p>{item.basis===pending&&<b>Until decided: </b>}{item.reason}</p>
   {origin&&<small>{origin}</small>}
  </div>
  <ul aria-label="Linked cases">{item.cases.map(c=><li key={c.id}>
   <a href={'#cases/'+c.id} onClick={leave}>{c.id===item.id?'Questions and next check':c.title}</a></li>)}</ul>
 </li>
}

function DecisionIndex({browse,back,wanted}){
 const [query,set]=useState('')
 const [basis,filter]=useState('')
 const [at,setAt]=useState('')
 const page=useRef(),menu=useRef()
 const words=query.trim().toLowerCase().split(/\s+/)
 const groups=areas.filter(group=>(!basis||basis===group.basis)&&words.every(word=>
  [group.title,group.source,group.rule,group.reason,group.basis].join(' ').toLowerCase().includes(word)))
 const found=searchDecisions(record,query)
 const shown=searchDecisions(found,'',basis)
 const topics=decisionTopics.map(([key,title])=>({key,title,items:shown.filter(d=>d.topic===key)})).filter(topic=>topic.items.length)
 const places=[...topics.map(topic=>[topic.key,topic.title,topic.items.length]),...(groups.length?[['areas','Rules by area',groups.length]]:[])]
 useLayoutEffect(()=>{
  const row=wanted&&page.current.querySelector('[data-decision="'+wanted+'"]')
  if(!row)return
  row.scrollIntoView({block:'center'})
  row.focus({preventScroll:true})
 },[])
 // Mark the topic at the top of the page. On a phone the row of topics follows.
 function follow(){
  const above=[...page.current.querySelectorAll('[data-topic]')].filter(el=>el.getBoundingClientRect().top<200)
  setAt(above.at(-1)?.dataset.topic||'')
 }
 useEffect(()=>{
  const button=menu.current?.querySelector('[aria-current]')
  if(button)menu.current.scrollTo({left:button.offsetLeft-menu.current.offsetLeft-16})
 },[at])
 function jump(key){
  const heading=page.current.querySelector('[data-topic="'+key+'"] h2')
  heading.scrollIntoView()
  heading.focus({preventScroll:true})
 }
 return <section className="book-rules scroller grow" aria-label="Decision index" ref={page} onScroll={follow}>
  <div className="rule-intro">
   <Btn icon="left" kind="text" onClick={back}>All cases</Btn>
   <h1>Product decisions</h1>
   <p>What the product owner decided, what this design proposes and what still needs an answer. Open a linked case to see the behavior.</p>
   <div className="decision-bases" role="group" aria-label="Show one kind of decision">
    {decisionBases.map(([name,meaning])=><button type="button" key={name} className={tones[name]||''} aria-pressed={basis===name} onClick={()=>filter(basis===name?'':name)}>
     <span><b>{found.filter(d=>d.basis===name).length}</b> {name}</span><small>{meaning}</small></button>)}
   </div>
   <div className="row wrap">
    <label className="inline-search grow"><I n="search"/><input placeholder="Find a decision or source" aria-label="Search product decisions" value={query} onChange={e=>set(e.target.value)}/></label>
    <Choice small label="Decision basis" value={basis} set={filter} options={['',...new Set(areas.map(a=>a.basis))].map(k=>[k,k||'All decisions'])}/>
    <small aria-live="polite">{count(shown.length,'decision')} · {count(groups.length,'area rule')}</small>
   </div>
  </div>
  {places.length?<div className="decision-layout">
   <nav className="decision-nav" aria-label="Decision topics" ref={menu}>
    {places.map(([key,title,n])=><button type="button" key={key} aria-current={key===at?'true':undefined} onClick={()=>jump(key)}><span>{title}</span> <small>{n}</small></button>)}
   </nav>
   <div className="decision-list">
    {topics.map(topic=><section key={topic.key} data-topic={topic.key}><h2 tabIndex={-1}>{topic.title}</h2>
     <ul>{topic.items.map(item=><Decision key={item.id} item={item} current={item.id===wanted}/>)}</ul></section>)}
    {!!groups.length&&<section className="rule-index" data-topic="areas"><h2 tabIndex={-1}>Rules by area</h2>
     {groups.map(group=><section className="rule-row" key={group.key}>
      <div><h3>{group.title}</h3><Basis name={group.basis}/></div>
      <div><strong>{group.rule}</strong><p>{group.reason}</p><small>{group.source}</small></div>
      <button onClick={()=>browse(group)} aria-label={'Browse '+group.title+' cases'}>{group.items.length} cases<I n="arrowRight" s={15}/></button>
     </section>)}
    </section>}
   </div>
  </div>:<div className="case-empty"><h2>No matching decisions</h2><Btn kind="soft" onClick={()=>{set('');filter('')}}>Clear filters</Btn></div>}
 </section>
}

export function Casebook({book,openCases,notes,setNotes,theme,setTheme,returnTo,renderTrial}){
 const [query,setQuery]=useState('')
 const [area,setArea]=useState('')
 const [type,setType]=useState('')
 const [status,setStatus]=useState('')
 const [round,restart]=useState(0)
 const [index,setIndex]=useState(!book.id)
 const list=useRef(),detail=useRef(),top=useRef(0)
 const results=findCases(query,area,type,status,notes)
 const target=cases.find(item=>item.id===book.id)
 const active=results.includes(target)?target:results[0]
 const pos=results.indexOf(active)
 const run=book.run&&target?.playable
 const issueCount=Object.values(notes).filter(n=>n.status==='issue').length
 const marked=Object.values(notes).filter(n=>n.status&&n.status!=='pending').length
 const select=id=>{openCases(id);setIndex(false)}
 const reset=()=>{setQuery('');setArea('');setType('');setStatus('')}
 useLayoutEffect(()=>{
  if(!run&&list.current)list.current.scrollTop=top.current
 },[run])
 useLayoutEffect(()=>{
  if(run)return
  const el=list.current?.querySelector('[aria-current="true"]')
  if(el)el.scrollIntoView({block:'nearest'})
  if(detail.current)detail.current.scrollTop=0
 },[active?.id,index,run])
 useEffect(()=>{
  if(target&&!results.includes(target))reset()
  if(target)setIndex(false)
 },[book.id])
 if(run)return renderTrial(target,()=>restart(n=>n+1),round)
 const save=delta=>setNotes(all=>({...all,[active.id]:{...all[active.id],...delta}}))
 const filter=set=>value=>{set(value);if(list.current)list.current.scrollTop=0}
 const back=()=>{setIndex(true);openCases(null)}
 const rules=!book.run&&/^rules(\/|$)/.test(book.id)
 const asked=rules?book.id.slice(6):''
 const wanted=record.some(d=>d.id===asked)?asked:''
 const behind=active?decisionsFor(record,active.id):[]
 const error=rules?asked!==wanted:book.id&&!target||book.run&&!run
 const browse=group=>{reset();setArea(group.key);select(cases.find(c=>c.area===group.key).id)}
 return <main className={'casebook '+(index||!active?'case-index':'case-detail')}>
  <header className="row book-top">
   <div className="signature"><span className="astraGlyph" aria-hidden="true"><svg width="22" height="22" viewBox="0 0 24 24"><path fill="currentColor" d="M12 0Q12.8 11.1 24 12Q12.8 12.9 12 24Q11.2 12.9 0 12Q11.2 11.1 12 0Z"/><circle cx="19.5" cy="4.5" r="1.5" fill="currentColor"/></svg></span>Astra</div>
   <Seg options={sections} label="Prototype sections" value="cases" set={k=>k==='cases'?back():returnTo(k)}/>
   <span className="grow"/>
   <div className="book-progress"><span>{marked} of {cases.length} checked{issueCount?' · '+issueCount+' need work':''}</span><progress value={marked} max={cases.length} aria-label="Review progress"/></div>
   <Btn label={theme==='light'?'Dark theme':'Light theme'} icon={theme==='light'?'moon':'sun'} onClick={()=>setTheme(theme==='light'?'dark':'light')}/>
   <Btn kind="outline" icon="external" label="Export all cases and review notes" onClick={()=>download(notes)}><span>Export Markdown</span></Btn>
   <Btn kind="soft" icon="archive" label="Save HTML with all review notes" onClick={()=>download(notes,true,rules?'':active?.id)}><span>Save HTML</span></Btn>
  </header>
  {error&&<div role="alert" className="case-alert row"><span className="grow">{rules?'Decision link not found. Search the list to find a decision.':target?'This entry is for review only.':'Case link not found. Search the library to find a case.'}</span>
   <Btn kind="outline" onClick={()=>rules?openCases('rules'):target?select(target.id):back()}>Dismiss</Btn></div>}
  {rules?<DecisionIndex key={wanted} wanted={wanted} browse={browse} back={()=>{reset();back()}}/>:<div className="book-body grow">
   <nav className="book-index" aria-label="Business cases">
    <div className="book-filter">
     <div className="book-caption"><h1>Business cases</h1><button className="book-rules-link" onClick={()=>openCases('rules')}>Decisions <I n="arrowNE" s={13}/></button></div>
     <p>{cases.length} cases · {checks} interactive · {decisions} open decisions</p>
     <label className="inline-search"><I n="search" s={16}/><input aria-label="Search cases" placeholder="Search cases or decisions" value={query} onChange={e=>filter(setQuery)(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&active)select(active.id);if(e.key==='Escape')setQuery('')}}/>{query&&<Btn icon="smallX" label="Clear search" onClick={()=>setQuery('')}/>}</label>
     <div className="row">
      <Choice small label="Case area" value={area} set={filter(setArea)} options={[['','All areas'],...areas.map(a=>[a.key,a.title])]}/>
      <Choice small label="Case type" value={type} set={filter(setType)} options={[['','All types'],['play','Interactive'],...Object.entries(kindName)]}/>
     </div>
     <div className="row">
      <span className="grow" aria-live="polite">{results.length} {results.length===1?'case':'cases'}</span>
      {(query||area||status||type)&&<button className="book-reset" onClick={reset}>Clear filters</button>}
      <Choice small label="Review filter" value={status} set={filter(setStatus)} options={[['','All reviews'],...Object.entries(reviewName)]}/>
     </div>
    </div>
    <div className="book-items scroller grow" ref={list} onScroll={e=>{top.current=e.currentTarget.scrollTop}}>
     {areas.map(group=>{
      const subset=results.filter(item=>item.area===group.key)
      if(!subset.length)return null
      return <section key={group.key}>
       <h2><span>{group.title}</span><small>{subset.length}</small></h2>
       {subset.map(item=><button key={item.id} onClick={()=>select(item.id)} data-case={item.id} aria-current={item===active?'true':undefined}>
        <span className={'case-code '+item.type}>{item.code}</span><span className="grow">{item.title}</span><Mark value={notes[item.id]?.status}/>
       </button>)}
      </section>
     })}
     {!active&&<div className="case-empty"><h3>No matching cases</h3><Btn kind="soft" onClick={reset}>Show all cases</Btn></div>}
    </div>
   </nav>
   {active?<section className="book-page" aria-label="Case details" data-case={active.id}>
    <div className="row book-path">
     <Btn icon="left" label="All cases" className="show-index" onClick={back}/>
     <div className="grow ellipsis"><b>{active.category}</b> <span> / </span> {active.code}</div>
     <small>{pos+1} of {results.length}</small>
     <Btn icon="left" label="Previous case" disabled={pos===0} onClick={()=>select(results[pos-1].id)}/>
     <Btn icon="right" label="Next case" disabled={pos===results.length-1} onClick={()=>select(results[pos+1].id)}/>
     {active.playable&&<Btn icon="play" kind="primary" onClick={()=>openCases(active.id,true)}>Try case</Btn>}
    </div>
    <div className="grow scroller" ref={detail}>
     <article className="case-article">
      <div className="row wrap case-stamp">
       <span className={'kind '+active.type}>{kindName[active.type]}</span>
       {active.playable&&<span className="inline"><I n={layouts.find(l=>l[0]===active.layout)[2]} s={15}/>{deviceName[active.layout]} · Sample data</span>}
       <span className="grow"/><Mark value={notes[active.id]?.status}/>
      </div>
      <h2>{active.title}</h2>
      <p>{active.given}</p>
      <section className="case-rule">
       <h3>{active.basis}</h3><strong>{active.rule}</strong><p>{active.reason}</p><small>{active.source}</small>
      </section>
      {!!behind.length&&<section className="case-decisions"><h3>Related decisions</h3>
       <ul>{behind.map(d=><li key={d.id}><Basis name={d.basis}/><a href={'#cases/rules/'+d.id}>{d.rule}</a></li>)}</ul></section>}
      <Path item={active}/>
      <CaseNotes key={active.id} note={notes[active.id]||{}} save={save}/>
     </article>
    </div>
   </section>:<div className="book-page case-empty"><I n="search" s={28}/><h2>No matches</h2><p>Try a different keyword or clear the filters.</p><Btn kind="soft" onClick={reset}>Show all cases</Btn></div>}
  </div>}
 </main>
}
