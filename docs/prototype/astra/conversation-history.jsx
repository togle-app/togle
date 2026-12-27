import React,{useState,useRef,useEffect} from 'react'
import {accounts} from './model'
import {findThread,iconFor,roles,threadRef,validThread} from './mcp'
import {Btn,GeniPage,I,Orb,Seg,useDesk} from './ui'

function useLibrary(){
 const {s,device,change,ask}=useDesk()
 const threads=s.threads.filter(row=>validThread(s,device,row))
 function open(row){
  const ref=threadRef(s,row.page,row.id)
  if(!validThread(s,device,ref)||ref.key!==row.key)return
  ask(null,{sourceRef:ref})
 }
 function pin(row){
  change(d=>{
   if(!validThread(d,device,row))return
   const t=findThread(d,row)
   if(t)t.pinned=!t.pinned
  })
 }
 return {threads,open,pin}
}

export function ThreadLink({page,id}){
 const {s,device,ask}=useDesk()
 const ref=threadRef(s,page,id)
 if(!validThread(s,device,ref))return null
 const linked=findThread(s,ref)
 return <button className="thread-link" aria-label={linked?'Open Geni conversation':'Ask Geni here'} onClick={()=>ask(null,{sourceRef:ref})}>
  <Orb s={20}/>{linked?'Geni conversation':page==='inbox'?'Ask about thread':'Ask about event'}<I n="arrowNE" s={13}/>
 </button>
}

export function TaskSessionLink({task,target,compact=false}){
 const {go,show,browseGeni}=useDesk()
 const {action,session,goal}=target
 if(action==='hidden'||action==='add'&&(compact||task.status==='done'))return null
 function open(){
  if(action==='add')return show('linkAgent',{task})
  if(action==='agent')return go('agents',session.id,{terminalOnly:true})
  if(action==='plan')return browseGeni({plan:goal?{id:goal.id}:{release:true}})
 }
 const label=action==='add'?'Add agent':action==='agent'?'Open agent':'Open plan'
 return <Btn kind={compact?'quiet':'text'} onClick={open}>{label}{!compact&&<I n="arrowNE" s={14}/>}</Btn>
}

export function ConversationHistory({section='all',hidden,back}){
 const {s,device,go,setGeni,openLive,browseGeni,ask,showAccount}=useDesk()
 const {threads,open,pin}=useLibrary()
 const desktop=device==='desk'
 const [tab,choose]=useState(['inbox','meetings',...(desktop?['live']:[])].includes(section)?section:'all')
 const [query,filter]=useState('')
 const panel=useRef(null)
 useEffect(()=>{
  if(hidden)return
  const target=panel.current.querySelector('button')
  target?.focus({preventScroll:true})
 },[hidden])
 const options=[['all','All'],['inbox','Inbox'],['meetings','Calendar'],...(desktop?[['live','Live']]:[])]
 const matches=value=>value.toLowerCase().includes(query.trim().toLowerCase())
 const matchesThread=x=>matches(x.title+' '+accounts[x.account].name+' '+roles[x.kind])
 const list=tab==='live'?[...(s.call?[s.call]:[]),...s.meetingHistory].filter(x=>desktop&&matches((x.event||s.recaps[x.id].event).title)):
  threads.filter(x=>(tab==='all'||x.page===tab)&&matchesThread(x)).sort((a,b)=>Number(!!b.pinned)-Number(!!a.pinned))
 function threadRow(x){
  return <div className="library-thread row" key={x.key}>
   <button className="grow library-row" onClick={()=>open(x)}><I n={iconFor(x.kind)} s={17}/><span className="grow"><b>{x.title}</b>
    <small className="ellipsis">{accounts[x.account].name} · {roles[x.kind]} · {x.events.at(-1)?.label||x.turns.at(-1)?.text||'Conversation'}</small></span></button>
   <Btn icon="pin" kind={x.pinned?'soft':'quiet'} label={x.pinned?'Unpin conversation':'Pin conversation'} onClick={()=>pin(x)} aria-pressed={!!x.pinned}/>
  </div>
 }
 return <aside ref={panel} className="geni conversation-history" aria-label="Conversation history" hidden={hidden}>
  <header className="row">
   <Btn icon="back" label="Back to Ask Geni" onClick={back}/>
   <h2 className="grow">Conversation history</h2>
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)}/>
  </header>
  <div className="library-body scroller grow">
   <Seg className="fill" label="Conversation type" options={options} value={tab} set={id=>{choose(id);filter('')}}/>
   {['inbox','meetings'].includes(tab)&&<button className="library-row area-shortcut" onClick={()=>ask(null,{areaPage:tab})}>
    <Orb s={25}/><span className="grow"><b>{tab==='inbox'?'Ask about Inbox':'Ask about Calendar'}</b><small>All accounts</small></span><I n="right" s={15}/>
   </button>}
   {['inbox','meetings'].includes(tab)&&<button className="account-link row" onClick={()=>showAccount(tab)}>
    <I n="bot" s={16}/><span className="grow">Account agents</span><I n="right" s={14}/>
   </button>}
   <label className="inline-search"><I n="search" s={16}/><input aria-label="Search conversations" type="search" value={query} placeholder="Search conversations…" onChange={e=>filter(e.target.value)}/></label>
   {tab==='live'&&<p>Private meeting questions and notes are only available on this desktop.</p>}
   <div className="library-list">
   {list.map(x=>{
    if(tab==='live')return <button key={x.id} className="library-row" onClick={()=>x===s.call?openLive():browseGeni({record:x.id})}>
     <I n="mic"/><span className="grow"><b>{(x.event||s.recaps[x.id].event).title}</b><small>{x.provider.name} · {x===s.call?'In progress':'Finished'} · {x.questions.length} private {x.questions.length===1?'question':'questions'}</small></span><I n="right"/>
    </button>
    return threadRow(x)
   })}
   </div>
   {!list.length&&<div className="library-empty"><I n={tab==='meetings'?'calendar2':tab==='live'?'mic':tab==='inbox'?'mail':'branch'} s={24}/>
    <b>{query?'No matching conversations':tab==='live'?'No live sessions yet':'No conversations yet'}</b>
    {!query&&tab==='all'&&<p>Ask about a message or prepare a meeting to find the conversation here.</p>}
    {!query&&['inbox','meetings'].includes(tab)&&<><p>{tab==='inbox'?'Draft with Geni or ask about a message.':'Prepare a brief or ask Geni about an event.'}</p>
     <Btn kind="text" onClick={()=>go(tab)}>{tab==='inbox'?'Open Inbox':'Open Calendar'}<I n="arrowRight" s={14}/></Btn></>}
   </div>}
  </div>
  {tab==='live'&&<footer className="library-actions"><Btn kind="soft" icon="mic" onClick={openLive}>{s.call?'Return to meeting':'Open live support'}</Btn></footer>}
 </aside>
}

export function MeetingRecord({id,back}){
 const {s,device,go}=useDesk()
 const row=device==='desk'&&s.meetingHistory.find(x=>x.id===id)
 const recap=s.recaps[id]
 if(!row||!recap)return <GeniPage title="Meeting unavailable" close={back}><p>Open live session history on the desktop that hosted this meeting.</p></GeniPage>
 const notes=s.localNotes['desk-'+id]
 return <GeniPage title={recap.event.title} close={back} backLabel="All live sessions"
  footer={s.events.some(e=>e.id===id)&&<Btn kind="soft" icon="calendar2" onClick={()=>go('meetings',id)}>Open Calendar</Btn>}>
  <div className="rows">
   <small className="inline"><I n="mic" s={16}/>{row.provider.name} · Finished · {Math.floor(row.seconds/60)}m {row.seconds%60}s</small>
   <div className="block"><h3>Shared recap</h3><p>{recap.summary}</p><p>{recap.action}</p></div>
   <h3 className="inline"><I n="lock" s={16}/>Private on this desktop</h3>
   {row.questions.map((q,i)=><div key={i}><b>{q.text}</b><p>{q.reply}</p></div>)}
   {notes&&<div><b>Notes</b><p className="multiline">{notes}</p></div>}
   {!notes&&!row.questions.length&&<p>No private questions or notes for this call.</p>}
  </div>
 </GeniPage>
}
