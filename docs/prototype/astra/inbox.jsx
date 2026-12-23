import React,{useState,useRef} from 'react'
import {useDesk,DesktopActions,MobileActions,Avatar,Orb,Top,I,Choice,Dot,Btn,Empty,Badge} from './ui'
import {mailGroup,releaseState,watchRelease} from './attention'
import {Suggestions} from './setup'
import {AgentTag,problem} from './agents'
import {connectionIssues,inboxKinds,inspect,kindOf,kindsFor,roles} from './mcp'
import {accounts,hosts,people,time,niceDate,range,isNew,scheduleDefaults,times,visible} from './model'

export function AccountChoice({kind,onSelect}){
 const {v,navigate}=useDesk()
 return <Choice label={kind+' account'} value={v.scope} options={[['all','All accounts'],['work','Work'],['personal','Personal']]} icon="agents" set={scope=>onSelect?onSelect(scope):navigate({scope})}/>
}
export function Connect({kind,account,title}){
 const {ask,show,s}=useDesk()
 const only=kind==='cal'?'calendar':roles[kind]||'inbox'
 const id=account==='all'?null:account
 const r=id&&kind!=='both'&&inspect(s,id,kind)
 return <Empty icon="orb" title={title||'Choose your '+only+' agent'} text={r?.id?problem(r):'Geni can find an agent on your computers with the right MCP tools.'}>
 <Btn kind="primary" onClick={()=>ask('Find my '+only+' agent',{intent:'connect',account:id,feature:kind,resume:kind==='cal'?'agenda':'summary'})}>Find with Geni <I n="arrowRight"/></Btn>
 <Btn kind="text" onClick={()=>show('settings',{tab:'accounts'})}>Manage agents</Btn></Empty>
}
function ThreadRow({m,selected}){
 const {s,select,device}=useDesk()
 const p=people[m.who],unread=isNew(s,m)
 return <button className={'thread-row '+(selected?'selected':'')+(unread?' unread':'')} onClick={()=>select('mailId',m.id)} aria-pressed={selected}>
 <Avatar who={m.who} size={35}/>
 <span className="threadline">
  <span className="row"><strong className="ellipsis">{p.name}</strong><span className="grow"/><time>{m.time}</time>{unread&&<i className="new-dot" title="Unread"/>}</span>
  <b className="ellipsis">{m.subject}</b>
  <span className="snippet ellipsis">{s.drafts[m.id]?<><em>Draft · </em>{s.drafts[m.id]}</>:s.replies[m.id]?.length?'You · '+s.replies[m.id].at(-1):m.preview}</span>
  <span className="row rowmeta"><Badge id={m.account} short/><span className="inline source-name"><I n={kindOf(m)} s={12}/>{m.channel||'Email'}</span>{s.snoozed[m.id]?<span className="inline"><I n="clock" s={12}/>{s.snoozed[m.id]}</span>:s.handled[m.id]?<span className="inline"><I n="check" s={13}/>Handled</span>:s.tasks.some(t=>t.link===m.id&&visible(s,device,t.host))?<span className="inline"><I n="tasks" s={12}/>Task</span>:m.id==='launch'?<span className="inline"><I n="calendar2" s={12}/>Meeting</span>:null}</span>
 </span></button>
}
export function Inbox(){
 const {s,v,show,narrow,navigate,ask,device}=useDesk()
 const [searching,setSearching]=useState(false)
 const source=v.source||'all'
 const selectedKinds=inboxKinds.filter(k=>v.scope==='all'||kindsFor(v.scope).includes(k))
 const filtered=selectedKinds.filter(k=>source==='all'||source===k)
 const list=s.inbox.filter(m=>filtered.includes(kindOf(m))&&(v.scope==='all'||m.account===v.scope)&&[m.subject,m.channel,roles[kindOf(m)],m.preview,people[m.who].name,m.body.join(' ')].join(' ').toLowerCase().includes(v.mailQuery.toLowerCase()))
 const active=list.filter(m=>!s.handled[m.id]&&!s.snoozed[m.id])
 const groups=['Your turn','Geni is watching','Waiting on others','Worth knowing'].map(name=>[name,active.filter(m=>mailGroup(s,m,device)===name)])
 const sets={focus:groups,all:[['All messages',list]],later:[['Snoozed',list.filter(m=>s.snoozed[m.id])]],handled:[['Handled',list.filter(m=>s.handled[m.id])]]}
 const rows=sets[v.mailbox].flatMap(g=>g[1])
 const m=rows.find(m=>m.id===v.mailId)||rows[0]
 React.useEffect(()=>{if(m?.id!==v.mailId)navigate({mailId:m?.id})},[m?.id,v.mailId])
 if(!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean)))return <section className="starter grow">
  <div className="row"><h1 className="grow">Inbox</h1><Btn icon="settings" label="Manage connections" onClick={()=>show('settings',{tab:'accounts'})}/><DesktopActions/><MobileActions/></div>
  <section className="welcome">
   <div className="welcome-orb"><I n="mail" s={19}/><Orb s={78}/><I n="calendar2" s={19}/></div>
   <h2>Use the agents you already have</h2>
   <p>One agent can handle email, Slack, Jira and your calendar. Choose an account to see its tools.</p>
   <Suggestions select={id=>ask('Use my '+accounts[id].name+' agent for all my tools',{feature:'both',intent:'connect',account:id,resume:'summary'})}/>
   <Btn kind="text" icon="geniSpark" onClick={()=>ask()}>Ask Geni in your own words</Btn>
   <div className="welcome-skip"><Btn kind="quiet" icon="terminal" onClick={()=>show('newSession',{plain:true})}>Skip setup and open a terminal</Btn></div>
  </section>
 </section>
 const inScope=id=>v.scope==='all'||v.scope===id
 const connected=Object.keys(s.access).some(id=>inScope(id)&&filtered.some(k=>s.access[id][k]))
 const email=Object.keys(s.access).find(id=>inScope(id)&&s.access[id].mail)
 const trouble=connectionIssues(s,filtered,v.scope)
 const changeScope=scope=>navigate({scope,source:'all',mailQuery:'',mailId:null,detail:!narrow})
 const feature=source==='all'?'both':source
 const openSetup=(feature)=>ask('Find an agent for '+(roles[feature]||'my inbox'),{intent:'connect',account:v.scope==='all'?null:v.scope,feature,resume:'summary'})
 return <>
 <section className="listcol">
  <header className="listhead">
   <div className="row"><h1 className="grow">Inbox</h1><Btn icon="search" label="Search inbox" onClick={()=>{setSearching(!searching);navigate({mailQuery:''})}}/><Btn icon="compose" label="Compose email" onClick={()=>email?show('compose',{account:email}):openSetup('mail')}/><MobileActions/></div>
   {searching?<label className="inline-search"><I n="search" s={15}/><input autoFocus placeholder="Search messages" aria-label="Search messages" value={v.mailQuery} onChange={e=>navigate({mailQuery:e.target.value})}/><button aria-label="Close search" onClick={()=>{navigate({mailQuery:''});setSearching(false)}}><I n="smallX" s={14}/></button></label>:<div className="row inbox-filters"><AccountChoice kind="Inbox" onSelect={changeScope}/><Choice label="Inbox source" value={source} options={[[ 'all','All sources'],...selectedKinds.map(k=>[k,roles[k]])]} set={source=>navigate({source,mailId:null,detail:!narrow})}/><div className="grow"/><Btn kind="quiet" icon="sliders" label="Inbox connections" onClick={()=>show('settings',{tab:'accounts'})}/></div>}
   <div className="tabs">{[['focus','Priority'],['all','All'],['later','Later'],['handled','Handled']].map(([id,text])=><button key={id} className={v.mailbox===id?'active':''} onClick={()=>navigate({mailbox:id,mailId:null})}>{text}</button>)}</div>
  </header>
  <div className="scroller grow">
   {trouble.map(r=><button className="warning box-link" key={r.account+r.kind} onClick={()=>r.issue==='offline'?show('settings',{tab:'devices',host:r.host}):ask('Check my '+accounts[r.account].name+' inbox agent',{intent:'connect',feature:r.kind,account:r.account,resume:'summary'})}><I n="alert" s={16}/><span>{accounts[r.account].name} · {r.kinds.map(k=>roles[k]).join(', ')} · {problem(r)}</span><I n="right" s={14}/></button>)}
   {!connected?(narrow?<Connect kind={feature} account={v.scope}/>:<div className="empty-list"><I n="mail" s={21}/><b>{trouble.length?'Inbox agent unavailable':'No inbox agent'}</b><span>Choose an agent with access to {roles[feature]||'your tools'}.</span><Btn kind="soft" onClick={()=>openSetup(feature)}>Find an agent</Btn></div>):rows.length===0?<Empty title={v.mailQuery?'No messages found':v.mailbox==='later'?'Nothing snoozed':v.mailbox==='handled'?'Nothing handled yet':'You’re caught up'} text={v.mailQuery?'Try a different word or account.':'Other conversations are still in All.'}><Btn kind="soft" onClick={()=>navigate({mailbox:'all',mailQuery:''})}>See all messages</Btn></Empty>:sets[v.mailbox].map(([title,group])=>group.length>0&&<section key={title} className="mailgroup">
   <div className="sectionCap">{title} <span>{group.length}</span></div>{group.map(item=><ThreadRow key={item.id} m={item} selected={(!narrow||v.detail)&&item.id===m?.id}/>)}</section>)}
  </div>
  {connected&&<div className="listfoot"><button className="row" onClick={()=>ask('Summarize '+(roles[source]||'my inbox'),{intent:'summary',source:roles[source]?source:undefined,wantsMail:true})}><Orb s={20}/>Summarize inbox<span className="grow"/><I n="arrowNE" s={14}/></button></div>}
 </section>
 <section className="detail maildetail">
 {m?<Message key={m.id} m={m} rows={rows}/>:<><Top><span className="grow muted">Inbox</span></Top>{!connected?<Connect kind={feature} account={v.scope}/>:<Empty title={v.mailQuery?'No matches':'Nothing to show'} text="Choose another view or search all messages."><Btn kind="soft" onClick={()=>navigate({mailbox:'all',mailQuery:''})}>Show all</Btn></Empty>}</>}
 </section>
 </>
}
export function TimeSuggestions({m,compact=false}){
 const {s,change,show,go,ask}=useDesk()
 const existing=s.events.find(e=>e.source===m.id&&e.invited)
 const cal=s.access[m.account].cal
 const route=inspect(s,m.account,'cal')
 const draft=scheduleDefaults(m)
 const options=times(s,1,30,null,draft.guests).filter(t=>!t.reason&&t.at>=840&&t.at%60===0).slice(0,2)
 const slot=options.find(t=>t.at===s.slots[m.id])?.at??options[0]?.at
 const review=(more=false)=>show('invite',{event:{...draft,at:slot??840},more})
 const connect=()=>ask('Find a time with Maya and Leo',{intent:'connect',feature:'cal',account:m.account,resume:'schedule',mailId:m.id})
 if(existing&&cal)return <div className="confirmed row"><span className="success-icon"><I n="checkCircle" s={20}/></span><div className="grow"><b>Invite sent in preview</b><p>{niceDate(existing.day)} · {range(existing.at,existing.duration)}</p></div><Btn kind="soft" onClick={()=>go('meetings',existing.id)}>Open meeting</Btn></div>
 return <section className={'suggestion '+(compact?'mini':'')}>
 {!compact&&<div className="suggestion-header"><Orb s={24}/>Geni<span className="suggestion-line"/> <span className="hint">{cal?'Calendar':'From this email'}</span>{cal&&<AgentTag account={m.account} kind="cal"/>}</div>}
 {!cal?<><h3>{route.id?problem(route):'Find a time for all three of you'}</h3><p>{route.id?'Your Work calendar uses '+route.name+'. I’ll keep Maya’s request here.':'Geni can ask an agent with access to your Work calendar.'}</p><Btn kind="primary" onClick={connect}>{route.id?'Check calendar agent':'Find calendar agent'}</Btn></>:<>
  <h3>{options.length?'Available tomorrow afternoon':'Let’s check another time'}</h3>
 <p>Wednesday, Sep 16 <span>·</span> 30 min <span>·</span> Berlin time</p>
 {Object.keys(s.bindings).filter(id=>s.bindings[id].cal&&!s.access[id].cal).map(id=><p className="problem" key={id}>{accounts[id].name} availability is missing.</p>)}
 <div className="pick-times" role="group" aria-label="Suggested meeting times">
 {options.map(({at})=><button key={at} className={slot===at?'picked':''} aria-pressed={slot===at} onClick={()=>change(d=>{d.slots[m.id]=at})}><span className="slotradio"/>{range(at,30)}</button>)}
 </div>
 <div className="row wrap suggest-action"><Btn kind="primary" onClick={()=>review(slot==null)}>Review invite<I n="arrowRight" s={15}/></Btn><Btn kind="text" onClick={()=>review(true)}>More times</Btn><div className="grow"/><PeopleHint guests={['maya','leo','alex']}/></div>
 </>}
 </section>
}
function PeopleHint({guests}){return <div className="people">{guests.map(w=><Avatar key={w} who={w} size={25}/>)}</div>}
function ReleaseReply({check,useDraft}){
 const {s,device,change,go}=useDesk()
 const {session,task,complete,watching,online,ready}=check
 const [timing,setTiming]=useState('now')
 const [replace,setReplace]=useState(false)
 const sent=!!s.replies.ship?.length
 const waiting=!complete&&timing==='later'
 const watch=()=>change(d=>watchRelease(d,device))
 const cancel=()=>change(d=>{d.release.watch=null})
 const approve=()=>{if(s.drafts.ship&&!replace)setReplace(true);else{useDraft(check.reply);setReplace(false)}}
 return <section className="suggestion release-reply">
 <div className="suggestion-header"><Orb/>Geni<span className="suggestion-line"/><span className="hint">Release checks</span></div>
 <button className="proof row" onClick={()=>go('agents',session.id)}>
 <span className={'meter '+(complete?'complete':'')} style={{'--pct':(100*s.release.passed/s.release.total)+'%'}}><I n={complete?'check':'bolt'} s={16}/></span>
 <span className="grow"><b>{check.summary}</b><small>{session.tool} · {hosts[session.host].name} · {online?'View terminal':'Last known result'}</small></span><I n="arrowNE" s={15}/></button>
 {!sent&&(!online||!ready?<div className="row wrap"><p>{!online?'The session is offline. Check the last result before replying.':'The check stopped. Review the task before replying.'}</p><Btn kind="soft" onClick={()=>go('tasks',task.id)}>Open task</Btn></div>:watching?<div role="status"><h3>Waiting for the last check</h3><p>I’ll bring this back for review when the export passes. Nothing will be sent.</p><Btn kind="text" onClick={cancel}>Stop watching</Btn></div>:<>
 {!complete&&<div className="tabs">{[['now','Reply now'],['later','When checks pass']].map(([id,text])=><button key={id} className={id===timing?'active':''} onClick={()=>setTiming(id)}>{text}</button>)}</div>}
 {complete&&<h3>Ready to reply</h3>}
 <p className="release-copy">{waiting?'I’ll wait for the final result, then prepare a reply for your approval.':check.reply.split('\n\n')[1]}</p>
 {complete&&s.drafts.ship?.includes('47 of 48')&&<p className="warning">Your draft still mentions the earlier result. Review the updated wording before sending.</p>}
 <div className="row wrap">{waiting?<Btn kind="primary" onClick={watch}>Watch checks</Btn>:<Btn kind="primary" onClick={approve}>{replace?'Replace my draft':s.drafts.ship?'Use this instead':'Use draft'}<I n="arrowRight" s={14}/></Btn>}
 <Btn kind="quiet" onClick={()=>go('tasks',task.id)}>Open task</Btn></div>
 </>)}
 </section>
}
function Message({m,rows}){
 const {s,change,ask,show,go,notify,select,narrow,device}=useDesk()
 const [showInfo,setInfo]=useState(false),[write,setWrite]=useState(false)
 const box=useRef(null)
 const kind=kindOf(m),channel=m.channel
 const target=channel?(kind==='jira'?'Comment on ':'Reply in ')+channel:'Reply to '+people[m.who].name
 const contact=people[m.who],i=rows.indexOf(m),draft=s.drafts[m.id]||''
 const linked=s.tasks.find(t=>t.link===m.id&&visible(s,device,t.host))
 const setDraft=text=>change(d=>{d.drafts[m.id]=text})
 const openReply=()=>{setWrite(true);requestAnimationFrame(()=>box.current?.focus())}
 const check=m.id==='ship'&&releaseState(s,device)
 const makeDraft=()=>{if(!draft.trim())setDraft(check?.online&&check.ready?check.reply:m.draft);openReply()}
 function handle(){
  const state=s.handled[m.id]
  change(d=>{d.handled[m.id]=!state;delete d.snoozed[m.id];d.seen[m.id]=true})
  notify(state?'Returned to Priority':'Marked as handled',()=>change(d=>{d.handled[m.id]=state;d.seen[m.id]=s.seen[m.id];d.snoozed[m.id]=s.snoozed[m.id]}))
 }
 function openTask(){linked?go('tasks',linked.id):show('newTask',{mailId:m.id})}
 return <>
 <Top>
  <Btn icon="clock" label={s.snoozed[m.id]?'Unsnooze':'Snooze'} onClick={()=>s.snoozed[m.id]?change(d=>{delete d.snoozed[m.id]}):show('snooze',{mailId:m.id})}/>
  <Btn icon={linked?'tasks':'addTask'} label={linked?'Open task':'Make task'} onClick={openTask}><span className="optional">{linked?'Open task':'Make task'}</span></Btn>
  <Btn icon={s.handled[m.id]?'retry':'checkCircle'} label={s.handled[m.id]?'Return to Priority':'Mark handled'} onClick={handle}><span className="optional">{s.handled[m.id]?'Reopen':'Mark handled'}</span></Btn>
  <div className="grow"/>
  <span className="muted counter">{i+1} of {rows.length}</span><Btn icon="left" label="Previous message" disabled={!i} onClick={()=>select('mailId',rows[i-1].id)}/><Btn icon="right" label="Next message" disabled={!rows[i+1]} onClick={()=>select('mailId',rows[i+1].id)}/>
 </Top>
 <div className="scroller reading grow"><article className="letter">
 <header><div className="row wrap subject"><h1>{m.subject}</h1><Badge id={m.account} short/><AgentTag account={m.account} kind={kind}/></div>
 <div className="row from"><Avatar who={m.who} size={42}/><div className="grow"><b>{contact.name}</b>{channel?<span className="inline meta channel"><I n={kind} s={15}/>{roles[kind]} · {channel}</span>:<button className="meta" onClick={()=>setInfo(x=>!x)} aria-expanded={showInfo}>to {accounts[m.account].address}<I n="chevron" s={13}/></button>}</div>
 <time>{m.time}</time><Btn icon="reply" label="Reply" onClick={openReply}/></div>
 {showInfo&&<div className="sender-details"><b>From</b> {contact.email}<br/><b>To</b> {accounts[m.account].address}<br/><b>Mailbox</b> {accounts[m.account].provider}</div>}</header>
 <div className="lettertext">{m.body.map((p,j)=><p key={j} className={!channel&&j===m.body.length-1?'signature-line':''}>{p}</p>)}</div>
 {check?<ReleaseReply check={check} useDraft={value=>{setDraft(value);openReply()}}/>:m.id==='launch'?<TimeSuggestions m={m}/>:<section className="suggestion other-suggestion"><div className="suggestion-header"><Orb/>Geni</div><p>{m.summary}</p><div className="row wrap">{linked?<Btn kind="soft" icon="tasks" onClick={openTask}>{linked.title}</Btn>:<Btn kind="soft" icon="addTask" onClick={openTask}>Make task</Btn>}<Btn kind="text" onClick={()=>ask('Summarize this '+(channel?'thread':'email'),{intent:'thread',mailId:m.id})}>Ask about this</Btn></div></section>}
 {s.replies[m.id]?.map((r,i)=><div className="mail-reply" key={i}><div className="row"><Avatar who="alex" size={26}/><b>You</b><Badge id={m.account} short/><span className="grow"/><span className="muted">{channel?'Posted':'Sent'} in preview</span></div><p>{r}</p></div>)}
 </article></div>
 <div className="reply-foot"><div className={'replybox '+(write||draft?'expanded':'')}>
 {(write||draft)&&<div className="row reply-to"><I n="reply" s={15}/><span>{channel?target:'To '+contact.name}</span><span className="grow"/><Badge id={m.account} short/><Btn label="Discard draft" icon="trash" onClick={()=>{setDraft('');setWrite(false);notify('Draft discarded',()=>setDraft(draft))}}/></div>}
 <div className="row replymain">{!write&&!draft&&<I n="reply"/>}<textarea rows={write||draft?3:1} value={draft} placeholder={(channel?target:'Reply to '+contact.name.split(' ')[0])+'…'} aria-label={target} ref={box} onFocus={()=>setWrite(true)} onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{if(e.key==='Escape'&&!draft)setWrite(false)}}/>
 {!write&&!draft&&<button className="draft-geni" onClick={makeDraft}><Orb s={19}/>Draft with Geni</button>}
 </div>
 {(write||draft)&&<div className="row replytools"><button className="draft-geni" onClick={()=>draft?ask('Help with my draft',{intent:'revise',mailId:m.id}):makeDraft()}><Orb s={19}/>{draft?'Improve draft':'Draft with Geni'}</button><div className="grow"/><Btn kind="primary" disabled={!draft.trim()} onClick={()=>show(channel?'post':'send',{kind,channel,mailId:m.id,text:draft,account:m.account})}>{kind==='jira'?'Review comment':'Review reply'}<I n="arrowRight" s={14}/></Btn></div>}
 </div></div>
 </>
}
