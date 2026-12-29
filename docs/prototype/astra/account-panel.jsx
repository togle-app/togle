import {SourceNotice,AccountTerminalButton} from './source-recovery.jsx'
import React,{useEffect,useRef,useState} from 'react'
import {accounts,people,time,niceDate,range,uid} from './model.js'
import {accountRecipient,accountRecipients,iconFor,kindOf,postAccountQuestion,roles,threadRef,validThread} from './mcp.js'
import {areaNames} from './account-scope.js'
import {accountReply} from './account-replies.js'
import {sourceStatus} from './check-status.js'
import {Avatar,Btn,Dot,I,Orb,Seg,ToolMark,useDesk} from './ui'

const titleFor=r=>accounts[r.account].name+' '+areaNames[r.page]+' agent'
const sources=r=>r.inputs.map(i=>roles[i.kind]).join(' · ')
const stateLabel=r=>r.access==='offline'?'Offline':!r.ready?'Unavailable':r.inputs.some(i=>i.issue)?'Partial access':'Connected'

export function ManageArea({page}){
 const {geni,geniMode,ask,setGeni,areaOverride,sourceRef,accountPane}=useDesk()
 const active=geni&&geniMode==='normal'&&areaOverride===page&&!sourceRef&&!accountPane
 // The area coordinator opens immediately. An account picker is only needed
 // for a direct question or explicit changes to a connection.
 return <Btn kind="soft" className="manage-area" aria-expanded={active} onClick={()=>active?setGeni(false):ask(null,{areaPage:page})}>
  <Orb s={19}/>Manage {areaNames[page]}<I n="arrowNE" s={14}/>
 </Btn>
}

function Recipients({page,manage}){
 const {s,device,showAccount,show,ask}=useDesk()
 const recipients=accountRecipients(s,device,page)
 const inbox=page==='inbox'
 const area=areaNames[page]
 return <div className="library-body scroller grow account-choices">
  {manage?<><button className="library-row area-shortcut" onClick={()=>ask(null,{areaPage:page})} aria-label={'Open '+area+' Geni'}>
   <Orb s={29}/><span className="grow"><b>{area} Geni</b><small>Ask across all connected accounts</small></span><I n="right" s={16}/>
  </button><h3>Account agents</h3></>:<p>Talk directly to one {area} agent. Your conversation with Geni stays where you left it.</p>}
  <div className="library-list">{recipients.map(r=><div key={r.ticket} className="row account-recipient">
   <button className="library-row grow" onClick={()=>showAccount(page,r)}
   aria-label={'Open '+titleFor(r)+(r.split?' for '+sources(r):'')}>
   <ToolMark name={r.name} s={23}/><span className="grow"><b>{accounts[r.account].name}</b>
    <small>{sources(r)}</small>
    <small>{r.name} · {s.devices[r.host].name}{stateLabel(r)!=='Connected'&&' · '+stateLabel(r)}</small></span>
   <I n="right" s={16}/>
  </button>
  {manage&&<Btn icon="sliders" kind="quiet" label={'Controls for '+titleFor(r)+(r.split?' for '+sources(r):'')} onClick={()=>showAccount(page,r,{controls:true})}/>}
  </div>)}</div>
  {recipients.some(r=>r.split)&&<p>These tools run on different agents. Choose the one responsible for your source.</p>}
  {!recipients.length&&<div className="library-empty"><I n="lock" s={24}/><b>No agents available</b>
   <p>{device==='desk'?'Connect an account to open its agent.':'Ask the computer owner to share access to Geni and the account. Summary access does not include direct chat.'}</p>
   {!manage&&device==='desk'&&<Btn kind="soft" onClick={()=>show('settings',{tab:'accounts'})}>Connected tools</Btn>}
  </div>}
  {manage&&<div className="area-management">
   <Btn icon="clock" kind="outline" onClick={()=>show('checkStatus',{kind:inbox?'inbox':'calendar',account:'all'})}>Check sources</Btn>
   <Btn icon="plug" kind="outline" onClick={()=>show('settings',{tab:'accounts'})}>{device==='desk'?'Connected tools':'Shared tools'}</Btn>
  </div>}
 </div>
}

function SourceControls({r,kinds,manage=false}){
 const {s,device,show}=useDesk()
 return <div className="direct-controls">
  {r.inputs.filter(i=>!kinds||kinds.includes(i.kind)).map(({kind,issue})=>{
   const row=sourceStatus(s,device,r.account,kind)
   if(!row)return null
   return <div className="direct-source" key={kind}>
    <div className="row"><I n={iconFor(kind)}/><b className="grow">{roles[kind]}</b><small>{issue?'Unavailable':row.schedule==='active'?'Scheduled':row.schedule==='paused'?'Paused':row.next}</small></div>
    {issue?<SourceNotice account={r.account} kind={kind}/>:<small>{row.latest?.failed?'Last check failed · ':''}Last update · {row.updated}{row.schedule==='active'&&' · Next '+row.next}</small>}
    <div className="row wrap">
     <Btn kind="soft" label={'Review '+roles[kind]+' checks'} onClick={()=>show('checkStatus',{kind:r.page==='inbox'?'inbox':'calendar',account:r.account,service:kind,direct:r})}>{row.reason?'Check status':'Review checks'}</Btn>
     {manage&&device==='desk'&&<Btn kind="text" label={'Manage '+roles[kind]+' connection'} onClick={()=>show('agentRoute',{account:r.account,kind})}>Connection</Btn>}
    </div>
   </div>
  })}
 </div>
}

function DirectAnswer({r,text}){
 const {s,device,setAccountPane,setRequest,go,showAccount}=useDesk()
 const result=accountReply(s,device,r,text)
 const name=accounts[r.account].name
 function open(id,prompt,intent){
  if(device==='phone'&&r.page==='meetings')return go('meetings',id)
  const ref=threadRef(s,r.page,id)
  if(!validThread(s,device,ref)||ref.account!==r.account||!r.inputs.some(i=>i.kind===ref.kind&&!i.issue))return
  setAccountPane(old=>({...old,item:ref}))
  if(prompt)setRequest({id:uid(),text:prompt,intent})
 }
 if(result.kind==='scope')return <><p>This chat is limited to {name} · {sources(r)}. Switch agents or go back to Geni for a broader question.</p>
  <Btn kind="soft" onClick={()=>showAccount(r.page)}>Choose another agent</Btn></>
 if(result.kind==='controls')return <><p>Review the source before changing its checks.</p><SourceControls r={r} kinds={result.kinds}/></>
 if(result.kind==='stale')return <><p>The last check failed. Refresh this calendar before relying on its availability.</p><SourceControls r={r} kinds={result.kinds}/></>
 if(result.kind==='free')return <><h3>{niceDate(result.day,true)} · Berlin</h3>
  <p>{name} calendar only. Check all calendars with Calendar Geni before booking.</p>
  {result.slots.length?result.slots.map(t=><div className="direct-slot" key={t.at}>{range(t.at,result.duration)}</div>):<p>No matching time in working hours.</p>}</>
 if(result.kind==='events')return <><h3>{niceDate(result.day,true)} · {name}</h3>
  <p>{!result.items.length?'No events in this account for that day.':device==='phone'?'Open an event to see its shared details.':result.prepare?'Choose an event to prepare.':'Choose an event to ask about it.'}</p>
  {result.items.map(e=><button className="g-result" key={e.id} onClick={()=>open(e.id,result.prepare?'Prepare a brief for this meeting':null,'brief')}>
   <span className="g-time">{time(e.at)}</span><span className="grow">{e.title}</span><I n="arrowNE" s={14}/>
  </button>)}</>
 if(result.kind==='messages')return <><h3>{result.label}</h3><p>{result.description} · {result.items.length} {result.items.length===1?'conversation':'conversations'}</p>
  {result.items.map(m=><button key={m.id} className="g-result" onClick={()=>open(m.id,result.draft?'Draft a reply':'Summarize this thread',result.draft?'reply':'thread')}>
   <Avatar who={m.who} size={26}/><span className="grow">{m.subject}<small>{people[m.who].name} · {roles[kindOf(m)]}</small></span><I n="arrowNE" s={14}/>
  </button>)}</>
 return null
}

function AccountChat({r,draft,edit}){
 const {s,device,change,setAccountPane,narrow}=useDesk()
 const rows=s.accountChats[r.chatKey]?.turns||[]
 const earlier=s.earlierQuestions?.[r.key]
 const latest=rows.at(-1)
 const scroller=useRef(null)
 const input=useRef(null)
 useEffect(()=>{
  const panel=scroller.current
  if(panel)panel.scrollTop=panel.querySelector('.current-turn')?.offsetTop-10||0
 },[latest?.id])
 useEffect(()=>{if(!narrow)input.current?.focus({preventScroll:true})},[])
 function send(text,typed=false){
  if(!text.trim())return
  const ok=change(d=>postAccountQuestion(d,device,r,uid(),text))
  if(ok&&typed)edit('')
 }
 const suggestions=r.page==='inbox'?[['What needs a reply?','inbox'],['Draft a reply','reply']]:
  [['What’s on my calendar today?','calendar2'],['Find 30 free minutes','clock']]
 if(!r.ready)return <div className="library-body direct-unavailable scroller grow">
  <h3>{stateLabel(r)}</h3><p>{r.access==='offline'?'Reconnect '+s.devices[r.host].name+' to continue here. ':''}Your question stays with this agent.</p>
  {r.inputs.filter(i=>i.issue).map(i=><SourceNotice key={i.kind} account={r.account} kind={i.kind}/>)}
  <Btn kind="soft" onClick={()=>setAccountPane(old=>({...old,controls:true}))}>Review controls</Btn>
 </div>
 return <>
  <div className="grow scroller g-chat" ref={scroller}>
   {r.inputs.filter(i=>i.issue).map(i=><SourceNotice key={i.kind} account={r.account} kind={i.kind}/>)}
   {earlier?.length>0&&<details className="earlier-questions">
    <summary>Earlier questions · {earlier.length}</summary>
    <p>Saved on this computer before the tools changed. These questions stay out of the current conversation.</p>
    {earlier.map((turn,i)=><blockquote key={i}>{turn.text}</blockquote>)}
   </details>}
   {!latest?<div className="g-welcome">
    <ToolMark name={r.name} s={34}/><h2>{accounts[r.account].name} · {areaNames[r.page]}</h2>
    <p>Talk directly to {r.name} on {s.devices[r.host].name}. Only this account’s {areaNames[r.page].toLowerCase()} is in scope.</p>
    {suggestions.map(([title,icon])=><button key={title} className="g-option" onClick={()=>send(title)}><I n={icon}/>{title}<span className="grow"/><I n="arrowNE" s={14}/></button>)}
   </div>:rows.map(turn=><div key={turn.id} className={'g-turn '+(latest===turn?'current-turn':'')}>
    <div className="ask-bubble">{turn.text}</div>
    {latest===turn?<div className="answer" aria-live="polite">
     <div className="row bygeni"><ToolMark name={r.name}/>{r.name} · {accounts[r.account].name}</div>
     <DirectAnswer r={r} text={turn.text}/>
    </div>:<button className="revisit" onClick={()=>send(turn.text)}><I n="history" s={14}/>Show current result</button>}
   </div>)}
  </div>
  <div className="g-compose"><div className="g-input">
   <textarea aria-label="Message account agent" ref={input} maxLength={2000} rows={2} value={draft}
    placeholder={'Ask the '+titleFor(r)+'…'} onChange={e=>edit(e.target.value)}
    onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();send(draft,true)}}}/>
   <div className="row"><small className="grow ellipsis">{r.temporary?'Temporary · 20 minutes':sources(r)}</small>
    <Btn label="Send to account agent" icon="arrowUp" kind="send" disabled={!draft.trim()} onClick={()=>send(draft,true)}/>
   </div>
  </div><small>Preview · Sample replies and controls</small></div>
 </>
}

export function AccountPanel({hidden,fromLibrary}){
 const {s,device,v,areaOverride,accountPane,showAccount,setAccountPane,backFromAccount,setGeni}=useDesk()
 const [drafts,save]=useState({})
 if(!accountPane||accountPane.item||hidden)return null
 const {page,recipient,controls,manage,returnClosed}=accountPane
 const r=accountRecipient(s,device,recipient)
 const label=r?titleFor(r):manage?'Manage '+areaNames[page]:areaNames[page]+' agents'
 const backLabel=manage&&recipient?'Back to Manage '+areaNames[page]:fromLibrary?'Back to conversation history':(areaOverride||v.page)===page?'Back to '+areaNames[page]+' Geni':'Back to Ask Geni'
 return <aside className="geni direct-agent" aria-label={label}>
  <header className="row">{(!returnClosed||recipient)&&<Btn autoFocus icon="back" label={backLabel} onClick={backFromAccount}/>}
   <h2 className="grow ellipsis" title={label}>{label}</h2>
   {r?.ready&&!r.inputs.some(i=>i.issue)&&<AccountTerminalButton quiet account={r.account} kind={r.inputs[0].kind}/>}
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)}/>
  </header>
  {!recipient?<Recipients page={page} manage={manage}/>:!r?<div className="library-body grow" role="alert">
   <h3>Agent access changed</h3><p>Choose the current assignment again. The previous conversation and draft stay with the original connection.</p>
   <Btn kind="soft" onClick={()=>showAccount(page)}>Choose agent</Btn>
  </div>:<>
   <button className="direct-identity row" aria-label="Switch account agent" onClick={()=>showAccount(page)}>
    <ToolMark name={r.name} s={20}/><span className="grow"><b>{r.name} · {s.devices[r.host].name}</b>
    <small className="ellipsis">{sources(r)}</small></span><Dot color={r.ready?'teal':'grey'}/><I n="chevron" s={14}/>
   </button>
   <div className="direct-tabs">
    <Seg label="Account agent view" className="fill" value={controls?'controls':'chat'} set={id=>setAccountPane(old=>({...old,controls:id==='controls'}))} options={[['chat','Chat','geniSpark'],['controls','Controls','sliders']]}/>
   </div>
   {controls?<section className="scroller grow library-body">
    <b>{accounts[r.account].address}</b><small>{r.profile} · {s.devices[r.host].name} · {stateLabel(r)}</small>
    <p>Check a source once or review its schedule. Changes apply only to the selected source.</p>
    <SourceControls r={r} manage/>
   </section>:<AccountChat key={r.ticket} r={r} draft={drafts[r.ticket]||''} edit={value=>save(old=>({...old,[r.ticket]:value}))}/>}
  </>}
 </aside>
}
