import React,{useState,useRef} from 'react'
import {useDesk,MobileActions,Avatar,Orb,Top,I,Choice,Dot,Btn,Empty,Badge} from './ui'
import {canStopWatch,mailGroup,releaseState,stopWatch,watchRelease,monitorScope,previewDeployment,startHostedWatch,stopHostedWatch} from './attention'
import {hasPro,serviceReady} from './plans'
import {outdatedDraft,setReplyDraft} from './release-drafts'
import {Suggestions} from './setup'
import {problem} from './agents'
import {ThreadLink} from './conversation-history'
import {ManageArea} from './account-panel'
import {postThread,threadRef,validThread,connectionIssues,inboxKinds,inspect,kindOf,kindsFor,roles} from './mcp'
import {accounts,people,time,niceDate,range,isNew,scheduleDefaults,times,uid,visible} from './model'

export function AccountChoice({kind,onSelect}){
 const {s,v,device,navigate}=useDesk()
 const choices=Object.keys(accounts).filter(id=>device==='desk'||inboxKinds.some(k=>s.bindings[id][k]))
 return <Choice label={kind+' account'} value={choices.includes(v.scope)?v.scope:'all'} options={[['all','All accounts'],...choices.map(id=>[id,accounts[id].name])]} icon="agents" set={scope=>onSelect?onSelect(scope):navigate({scope})}/>
}
export function Connect({kind,account,title}){
 const {ask,show,s,device}=useDesk()
 const only=kind==='cal'?'calendar':roles[kind]||'inbox'
 const id=account==='all'?null:account
 const r=id&&kind!=='both'&&inspect(s,id,kind)
 if(device==='phone')return <Empty icon="lock" title={title||'No shared '+only} text="Check the connection and phone access on your desktop.">
  <Btn kind="soft" onClick={()=>show('settings',{tab:'accounts'})}>Shared connections</Btn></Empty>
 return <Empty icon="orb" title={title||'Connect your '+only} text={r?.id?problem(s,r):'Choose an account to use with Geni across your devices.'}>
 <Btn kind="primary" onClick={()=>ask('Connect my '+only,{intent:'connect',account:id,feature:kind,resume:kind==='cal'?'agenda':'summary'})}>Find with Geni <I n="arrowRight"/></Btn>
 <Btn kind="text" onClick={()=>show('settings',{tab:'accounts'})}>Manage connections</Btn></Empty>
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
  <span className="row rowmeta"><Badge id={m.account} short/><span className="inline source-name"><I n={kindOf(m)} s={12}/>{m.channel||'Email'}</span>{m.summaryOnly?<span className="inline"><I n="lock" s={12}/>Summary only</span>:s.snoozed[m.id]?<span className="inline"><I n="clock" s={12}/>{s.snoozed[m.id]}</span>:s.handled[m.id]?<span className="inline"><I n="check" s={13}/>Handled</span>:s.tasks.some(t=>t.link===m.id&&visible(s,device,t.host))?<span className="inline"><I n="tasks" s={12}/>Task</span>:m.id==='launch'?<span className="inline"><I n="calendar2" s={12}/>Meeting</span>:null}</span>
 </span></button>
}
export function Inbox(){
 const {s,v,show,narrow,navigate,ask,device}=useDesk()
 const [searching,setSearching]=useState(!!v.mailQuery)
 function closeSearch(){navigate({mailQuery:''});setSearching(false)}
 const selectedKinds=inboxKinds.filter(k=>device==='phone'?Object.keys(s.bindings).some(id=>(v.scope==='all'||id===v.scope)&&s.bindings[id][k]):v.scope==='all'||kindsFor(v.scope).includes(k))
 const source=selectedKinds.includes(v.source)?v.source:'all'
 React.useEffect(()=>{if(device==='phone'&&v.scope!=='all'&&!selectedKinds.length)navigate({scope:'all',source:'all',mailQuery:''})},[device,v.scope,selectedKinds.length])
 const filtered=selectedKinds.filter(k=>source==='all'||source===k)
 const list=s.inbox.filter(m=>filtered.includes(kindOf(m))&&(v.scope==='all'||m.account===v.scope)&&[m.subject,m.channel,roles[kindOf(m)],m.preview,people[m.who].name,m.body?.join(' ')].join(' ').toLowerCase().includes(v.mailQuery.toLowerCase()))
 const active=list.filter(m=>!s.handled[m.id]&&!s.snoozed[m.id])
 const groups=['Your turn','Geni is watching','Waiting on others','Worth knowing'].map(name=>[name,active.filter(m=>mailGroup(s,m,device)===name)])
 const sets={focus:groups,all:[['All messages',list]],later:[['Snoozed',list.filter(m=>s.snoozed[m.id])]],handled:[['Handled',list.filter(m=>s.handled[m.id])]]}
 const rows=sets[v.mailbox].flatMap(g=>g[1])
 const hiddenMatches=!!v.mailQuery&&!rows.length&&list.length>0
 const resetSearch=()=>navigate(hiddenMatches?{mailbox:'all'}:{mailbox:'all',mailQuery:''})
 const m=rows.find(m=>m.id===v.mailId)||rows[0]
 React.useEffect(()=>{if(m?.id!==v.mailId)navigate({mailId:m?.id})},[m?.id,v.mailId])
 if(device==='desk'&&!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean)))return <section className="starter grow">
  <div className="row"><h1 className="grow">Inbox</h1><ManageArea page="inbox"/><Btn icon="settings" label="Manage connections" onClick={()=>show('settings',{tab:'accounts'})}/><MobileActions/></div>
  <section className="welcome">
   <div className="welcome-orb"><I n="mail" s={19}/><Orb s={78}/><I n="calendar2" s={19}/></div>
   <h2>Connect your inbox</h2>
   <p>Choose an account to add email, Slack, Jira and your calendar.</p>
   <Suggestions select={id=>ask('Connect my '+accounts[id].name+' tools',{feature:'both',intent:'connect',account:id,resume:'summary'})}/>
   <Btn kind="text" icon="geniSpark" onClick={()=>ask()}>Ask Geni in your own words</Btn>
   <div className="welcome-skip"><Btn kind="quiet" icon="terminal" onClick={()=>show('newSession',{plain:true})}>Skip setup and open a terminal</Btn></div>
  </section>
 </section>
 const inScope=id=>v.scope==='all'||v.scope===id
 const connected=Object.keys(s.access).some(id=>inScope(id)&&filtered.some(k=>s.access[id][k]))
 const email=Object.keys(s.access).find(id=>inScope(id)&&s.access[id].mail&&!s.access[id].mail.summaryOnly)
 const trouble=connectionIssues(s,filtered,v.scope)
 const changeScope=scope=>navigate({scope,source:'all',mailQuery:'',mailId:null,detail:!narrow})
 const feature=source==='all'?'both':source
 const openSetup=(feature)=>device==='phone'?show('settings',{tab:'accounts'}):ask('Connect '+(roles[feature]||'my inbox'),{intent:'connect',account:v.scope==='all'?null:v.scope,feature,resume:'summary'})
 return <>
 <section className="listcol">
  <header className="listhead">
   <div className="row"><h1 className="grow">Inbox</h1><Btn icon="clock" label="Check status" onClick={()=>show('checkStatus',{kind:'inbox',account:v.scope})}/><Btn icon="search" label="Search inbox" onClick={()=>{setSearching(!searching);navigate({mailQuery:''})}}/>{(device==='desk'||email)&&<Btn icon="compose" label="Compose email" onClick={()=>email?show('compose',{account:email}):openSetup('mail')}/>}<MobileActions/></div>
   <ManageArea page="inbox"/>
   {searching?<label className="inline-search"><I n="search" s={15}/><input autoFocus placeholder="Search messages" aria-label="Search messages" value={v.mailQuery} onChange={e=>navigate({mailQuery:e.target.value})} onKeyDown={e=>{if(e.key==='Escape'){e.stopPropagation();closeSearch()}}}/><button aria-label="Close search" onClick={closeSearch}><I n="smallX" s={14}/></button></label>:<div className="row inbox-filters"><AccountChoice kind="Inbox" onSelect={changeScope}/><Choice label="Inbox source" value={source} options={[[ 'all','All sources'],...selectedKinds.map(k=>[k,roles[k]])]} set={source=>navigate({source,mailId:null,detail:!narrow})}/><div className="grow"/><Btn kind="quiet" icon="sliders" label="Inbox connections" onClick={()=>show('settings',{tab:'accounts'})}/></div>}
   <div className="tabs">{[['focus','Priority'],['all','All'],['later','Later'],['handled','Handled']].map(([id,text])=><button key={id} className={v.mailbox===id?'active':''} aria-pressed={v.mailbox===id} onClick={()=>navigate({mailbox:id,mailId:null})}>{text}</button>)}</div>
  </header>
  <div className="scroller grow">
   {trouble.map(r=><button className="warning box-link" key={r.account+r.kind} onClick={()=>r.issue==='offline'?show('settings',{tab:'devices',host:r.host}):device==='phone'?show('settings',{tab:'accounts'}):ask('Check my '+accounts[r.account].name+' inbox',{intent:'connect',feature:r.kind,account:r.account,resume:'summary'})}><I n="alert" s={16}/><span>{accounts[r.account].name} · {r.kinds.map(k=>roles[k]).join(', ')} · {problem(s,r)}</span><I n="right" s={14}/></button>)}
   {!connected?(narrow?<Connect kind={feature} account={v.scope}/>:<div className="empty-list"><I n="mail" s={21}/><b>{trouble.length?'Inbox unavailable':'Connect your inbox'}</b><span>Choose an account for {roles[feature]||'your tools'}.</span><Btn kind="soft" onClick={()=>openSetup(feature)}>Connect</Btn></div>):rows.length===0?<Empty title={hiddenMatches?'No matches in this view':v.mailQuery?'No messages found':v.mailbox==='later'?'Nothing snoozed':v.mailbox==='handled'?'Nothing handled yet':'You’re caught up'} text={hiddenMatches?'Matching conversations are in All.':v.mailQuery?'Try a different word or account.':'Other conversations are still in All.'}><Btn kind="soft" onClick={resetSearch}>{hiddenMatches?'Show matching messages':'See all messages'}</Btn></Empty>:sets[v.mailbox].map(([title,group])=>group.length>0&&<section key={title} className="mailgroup">
   <div className="sectionCap">{title} <span>{group.length}</span></div>{group.map(item=><ThreadRow key={item.id} m={item} selected={(!narrow||v.detail)&&item.id===m?.id}/>)}</section>)}
  </div>
  {connected&&<div className="listfoot"><button className="row" onClick={()=>ask('Summarize '+(roles[source]||'my inbox'),{intent:'summary',source:roles[source]?source:undefined,wantsMail:true})}><Orb s={20}/>Summarize inbox<span className="grow"/><I n="arrowNE" s={14}/></button></div>}
 </section>
 <section className="detail maildetail">
 {m?.summaryOnly?<SharedSummary m={m}/>:m?<Message key={m.id} m={m} rows={rows}/>:<><Top><span className="grow muted">Inbox</span></Top>{!connected?<Connect kind={feature} account={v.scope}/>:<Empty title={hiddenMatches?'No matches in this view':v.mailQuery?'No matches':'Nothing to show'} text={hiddenMatches?'Open All to see the matching conversations.':'Choose another view or search all messages.'}/>}</>}
 </section>
 </>
}
function SharedSummary({m}){
 const {s}=useDesk()
 const route=s.access[m.account][kindOf(m)]
 return <>
  <Top><Badge id={m.account} short/><span className="grow"/><I n="lock" s={14}/>Summary only</Top>
  <div className="scroller reading grow"><article className="letter">
   <header><h1>{m.subject}</h1><p className="meta">{people[m.who].name} · {m.channel||'Email'} · {m.time}</p></header>
   <div className="lettertext"><p>{m.summary}</p></div>
   <p className="note"><I n="lock"/>To open the conversation or reply, enable Allow Inbox conversations on {s.devices[route.host].name}.</p>
  </article></div>
 </>
}
export function TimeSuggestions({m,compact=false}){
 const {s,change,show,go,ask,device}=useDesk()
 if(m.summaryOnly)return null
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
 {!compact&&<div className="suggestion-header"><Orb s={24}/>Geni<span className="suggestion-line"/> <span className="hint">{cal?'Calendar':'From this email'}</span></div>}
 {device==='phone'&&!cal&&!route.id?<><h3>Calendar access needed</h3><p>Enable calendar sharing on your desktop before checking availability.</p></>:!cal?<><h3>{route.id?problem(s,route):'Find a time for all three of you'}</h3><p>{route.id?'Reconnect your Work calendar to check availability. Maya’s request stays here.':'Connect your Work calendar to find an available time.'}</p><Btn kind="primary" onClick={connect}>{route.id?'Check calendar':'Connect calendar'}</Btn></>:<>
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
// Today and Ask Geni lead to the same explicit review as the Inbox action.
export function useMonitorRequest(){
 const {s,device,show,go,notify,setGeni}=useDesk()
 return ()=>{
  if(device!=='desk')return false
  if(!hasPro(s)){show('plan',{feature:'monitor'});return false}
  const check=releaseState(s,device)
  if(!check?.available||!check.ready||!s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)||s.replies.ship?.length){
   notify('Open Maya’s Friday request and check the linked release before setting up a watch.')
   return false
  }
  setGeni(false)
  go('inbox','ship',{monitorRequest:true,mailQuery:''})
  return true
 }
}
function HostedWatch({check,approval,close,draft}){
 const {s,change}=useDesk()
 const evidence=check.deployment
 const local=()=>{
  if(s.plan?.monitor)change(d=>stopHostedWatch(d))
  close()
 }
 const event=status=>change(d=>previewDeployment(d,status))
 if(!serviceReady(s)||(!evidence&&(!approval?.scope||approval.scope!==monitorScope(s))))return <>
  <h3>{serviceReady(s)?'Review the connection again':'Hosted monitoring is unavailable'}</h3>
  <p>Keep checking on your computer while it’s awake. Your local work and drafts stay here.</p>
  <Btn kind="soft" onClick={local}>Continue locally</Btn>
 </>
 if(!evidence)return <>
  <h3>Watch while you’re away?</h3>
  <p>Let Togle Pro read GitHub deployment events for <b>{check.session.project}</b> · <b>{check.revision}</b> and flag changes before Maya’s 3 PM call. Your messages and source code stay local.</p>
  <p>Geni can prepare a reply when you return. You decide what to send.</p>
  <div className="row wrap"><Btn kind="primary" onClick={()=>{
   if(change(d=>startHostedWatch(d,approval.scope)))close()
  }}>Start hosted watch</Btn><Btn kind="text" onClick={close}>Continue locally</Btn></div>
 </>
 const waiting=evidence.status==='watching'
 return <>
  <div role="status"><h3>{evidence.title}</h3>
   <p>{waiting?'Togle Pro can follow this revision while your laptop sleeps. Local agents need an awake computer.':evidence.summary}</p>
   <p className="meta">GitHub deployments · {check.session.project} · {evidence.revision} · Read only</p>
  </div>
  {waiting?<Btn kind="soft" onClick={()=>event('staging')}>Preview laptop sleep</Btn>:<>
   <details><summary>Preview another result</summary>
    <div className="row wrap">{[['staging','Staging'],['production','Production'],['unknown','Unavailable']].map(([status,label])=>
     <Btn key={status} kind="soft" disabled={status===evidence.status} onClick={()=>event(status)}>{label}</Btn>)}</div>
   </details>
   <p>{evidence.status==='unknown'?'Deployment data was unavailable while you were away.':'Togle received this event while your laptop slept.'} The local check is separate.</p>
  </>}
  <div className="row wrap">{!waiting&&check.online&&check.available&&draft}<Btn kind="text" onClick={local}>Stop hosted watch</Btn></div>
 </>
}
function ReleaseReply({check,useDraft}){
 const {s,v,device,change,go,show,navigate}=useDesk()
 const {session,task,complete,watching,online,ready}=check
 const [timing,setTiming]=useState('now')
 const [approval,setApproval]=useState(null)
 const [confirmedDraft,setConfirmedDraft]=useState(null)
 const replace=!!s.drafts.ship&&confirmedDraft?.text===s.drafts.ship&&confirmedDraft.version===check.version
 const sent=!!s.replies.ship?.length
 const waiting=!complete&&timing==='later'
 const watch=()=>change(d=>watchRelease(d,device))
 const review=()=>hasPro(s)?setApproval({scope:monitorScope(s)}):show('plan',{feature:'monitor'})
 React.useEffect(()=>{
  if(!v.monitorRequest||device!=='desk')return
  navigate({monitorRequest:false})
  if(!s.plan?.monitor)review()
 },[v.monitorRequest])
 const away=device==='desk'&&<Btn kind="text" onClick={review}>Watch while I’m away</Btn>
 const cancel=canStopWatch(s,device)&&<Btn kind="text" onClick={()=>change(d=>stopWatch(d,device))}>Stop watching</Btn>
 const approve=()=>{if(s.drafts.ship&&!replace)setConfirmedDraft({text:s.drafts.ship,version:check.version});else{useDraft(check.reply,check.version);setConfirmedDraft(null)}}
 const draft=<Btn kind="primary" onClick={approve}>{replace?'Replace my draft':s.drafts.ship?'Use this instead':'Use draft'}<I n="arrowRight" s={14}/></Btn>
 return <section className="suggestion release-reply">
 <div className="suggestion-header"><Orb/>Geni<span className="suggestion-line"/><Btn kind="text" onClick={()=>show('goalDetails',{release:true})}>View plan <I n="arrowNE" s={14}/></Btn></div>
 <button className="proof row" onClick={()=>go('agents',session.id)}>
 <span className={'meter '+(complete?'complete':'')} style={{'--pct':(100*s.release.passed/s.release.total)+'%'}}><I n={!online?'offline':complete?'check':'bolt'} s={16}/></span>
 <span className="grow"><b>{check.summary}</b><small>{online?'Staging · '+check.revision:'Last known result · '+check.checkedAt}</small></span><I n="arrowNE" s={15}/></button>
 {!sent&&(device==='desk'&&(approval||s.plan?.monitor)?<HostedWatch check={check} approval={approval} close={()=>setApproval(null)} draft={draft}/>:!online?<div className="row wrap"><p>{s.devices[check.task.host].name} is offline. {check.following?'Watching will resume on reconnect.':'This is the last known result.'}</p>
  <Btn kind="soft" onClick={()=>show('settings',{tab:'devices',host:task.host})}>Reconnect</Btn>{check.following&&cancel}</div>:
  check.fixing?<p>{check.coordinating?'The repair plan is in progress.':'The repair plan is paused.'} Review the plan before confirming Friday.</p>:
  !check.available&&!complete?<p>Geni is unavailable. Check access in Settings or open the release task.</p>:
  check.failed?<div><p>The New York export failed on staging. Review a repair plan before confirming Friday.</p><Btn kind="primary" onClick={()=>show('planGoal',{release:true})}>Plan a fix</Btn></div>:
  !ready?<p>The check stopped. Review the task before replying.</p>:watching?<div role="status"><h3>Waiting for the last check</h3><p>I’ll bring this back for review when the export passes. Nothing will be sent.</p>{cancel}</div>:<>
 {!complete&&<div className="tabs">{[['now','Reply now'],['later','When checks pass']].map(([id,text])=><button key={id} className={id===timing?'active':''} onClick={()=>setTiming(id)}>{text}</button>)}</div>}
 {complete&&<h3>Ready to reply</h3>}
 <p className="release-copy">{waiting?'Keep '+(device==='desk'&&task.host==='pc'?'this computer':s.devices[task.host].name)+' awake to watch the last check. I’ll prepare a reply for your approval.':check.reply.split('\n\n')[1]}</p>
 <div className="row wrap">{waiting?<><Btn kind="primary" onClick={watch}>Watch checks</Btn>{away}</>:<>{draft}{complete&&away}</>}</div>
 </>)}
 {!sent&&outdatedDraft(s,check,s.drafts.ship)&&<p className="warning">Your draft uses an earlier result. Review the updated wording before sending.</p>}
 </section>
}
function Message({m,rows}){
 const {s,change,ask,show,go,notify,select,narrow,device}=useDesk()
 const [showInfo,setInfo]=useState(false),[write,setWrite]=useState(false)
 const box=useRef(null)
 const kind=kindOf(m),channel=m.channel
 const target=channel?(kind==='jira'?'Comment on ':'Reply in ')+channel:'Reply to '+people[m.who].name
 const contact=people[m.who],i=rows.indexOf(m),draft=s.drafts[m.id]||''
 const canAsk=validThread(s,device,threadRef(s,'inbox',m.id))
 const linked=s.tasks.find(t=>t.link===m.id&&visible(s,device,t.host))
 const setDraft=(text,version,base)=>change(d=>setReplyDraft(d,m.id,text,version,base))
 const beginReply=()=>setWrite(true)
 const openReply=()=>{beginReply();requestAnimationFrame(()=>box.current?.focus())}
 const check=m.id==='ship'&&releaseState(s,device)
 const offerTask=canAsk&&!linked&&!check&&m.id!=='launch'
 function makeDraft(){
  if(!canAsk||draft.trim())return
  const ref=threadRef(s,'inbox',m.id)
  const generated=check?.online&&(check.ready||check.failed)
  const ok=change(d=>{
   if(d.drafts[m.id]?.trim()||!postThread(d,device,ref,{id:uid(),intent:'reply',text:'Draft a reply',mailId:m.id,account:m.account}))return false
   setReplyDraft(d,m.id,generated?check.reply:m.draft,generated?check.version:undefined)
   return true
  })
  if(ok)openReply()
 }
 function handle(){
  const state=s.handled[m.id]
  change(d=>{d.handled[m.id]=!state;delete d.snoozed[m.id];d.seen[m.id]=true})
  notify(state?'Returned to Priority':'Marked as handled',()=>change(d=>{d.handled[m.id]=state;d.seen[m.id]=s.seen[m.id];d.snoozed[m.id]=s.snoozed[m.id]}))
 }
 function openTask(){linked?go('tasks',linked.id):show('newTask',{mailId:m.id})}
 return <>
 <Top>
  <Btn icon="clock" label={s.snoozed[m.id]?'Unsnooze':'Snooze'} onClick={()=>s.snoozed[m.id]?change(d=>{delete d.snoozed[m.id]}):show('snooze',{mailId:m.id})}/>
  {!offerTask&&<Btn icon={linked?'tasks':'addTask'} label={linked?'Open task':'Make task'} onClick={openTask}><span className="optional">{linked?'Open task':'Make task'}</span></Btn>}
  <Btn icon={s.handled[m.id]?'retry':'checkCircle'} label={s.handled[m.id]?'Return to Priority':'Mark handled'} onClick={handle}><span className="optional">{s.handled[m.id]?'Reopen':'Mark handled'}</span></Btn>
  <div className="grow"/>
  <span className="muted counter">{i+1} of {rows.length}</span><Btn icon="left" label="Previous message" disabled={!i} onClick={()=>select('mailId',rows[i-1].id)}/><Btn icon="right" label="Next message" disabled={!rows[i+1]} onClick={()=>select('mailId',rows[i+1].id)}/>
 </Top>
 <div className="scroller reading grow"><article className="letter">
 <header><div className="row wrap subject"><h1>{m.subject}</h1><Badge id={m.account} short/><ThreadLink page="inbox" id={m.id}/></div>
 <div className="row from"><Avatar who={m.who} size={42}/><div className="grow"><b>{contact.name}</b>{channel?<span className="inline meta channel"><I n={kind} s={15}/>{roles[kind]} · {channel}</span>:<button className="meta" onClick={()=>setInfo(x=>!x)} aria-expanded={showInfo}>to {accounts[m.account].address}<I n="chevron" s={13}/></button>}</div>
 <time>{m.time}</time><Btn icon="reply" label="Reply" onClick={openReply}/></div>
 {showInfo&&<div className="sender-details"><b>From</b> {contact.email}<br/><b>To</b> {accounts[m.account].address}<br/><b>Mailbox</b> {accounts[m.account].provider}</div>}</header>
 <div className="lettertext">{m.body.map((p,j)=><p key={j} className={!channel&&j===m.body.length-1?'signature-line':''}>{p}</p>)}</div>
 {!canAsk?<p className="note">Geni is unavailable on {s.devices[s.access[m.account][kind].host].name}. You can still write a reply.</p>:check?<ReleaseReply check={check} useDraft={(value,version)=>{setDraft(value,version);openReply()}}/>:m.id==='launch'?<TimeSuggestions m={m}/>:<section className="suggestion other-suggestion"><div className="suggestion-header"><Orb/>Geni</div><p>{m.summary}</p>{offerTask&&<Btn kind="soft" icon="addTask" onClick={openTask}>Make task</Btn>}</section>}
 {s.replies[m.id]?.map((r,i)=><div className="mail-reply" key={i}><div className="row"><Avatar who="alex" size={26}/><b>You</b><Badge id={m.account} short/><span className="grow"/><span className="muted">{channel?'Posted':'Sent'} in preview</span></div><p>{r}</p></div>)}
 </article></div>
 <div className="reply-foot"><div className={'replybox '+(write||draft?'expanded':'')}>
 {(write||draft)&&<div className="row reply-to"><I n="reply" s={15}/><span>{channel?target:'To '+contact.name}</span><span className="grow"/><Badge id={m.account} short/><Btn label="Discard draft" icon="trash" onClick={()=>{setDraft('');setWrite(false);notify('Draft discarded',()=>change(d=>{if(!d.drafts[m.id]&&d.replies[m.id]?.length===s.replies[m.id]?.length)setReplyDraft(d,m.id,draft,s.release.draftVersion??null,s.release.draftBase)}))}}/></div>}
 <div className="row replymain">{!write&&!draft&&<I n="reply"/>}<textarea rows={write||draft?3:1} value={draft} placeholder={(channel?target:'Reply to '+contact.name.split(' ')[0])+'…'} aria-label={target} ref={box} onFocus={beginReply} onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{if(e.key==='Escape'&&!draft)setWrite(false)}}/>
 {canAsk&&!write&&!draft&&<button className="draft-geni" onClick={makeDraft}><Orb s={19}/>Draft with Geni</button>}
 </div>
 {(write||draft)&&<div className="row replytools">{canAsk&&<button className="draft-geni" onClick={()=>draft?ask('Help with my draft',{intent:'revise',mailId:m.id}):makeDraft()}><Orb s={19}/>{draft?'Improve draft':'Draft with Geni'}</button>}<div className="grow"/><Btn kind="primary" disabled={!draft.trim()} onClick={()=>show(channel?'post':'send',{kind,channel,mailId:m.id,text:draft,account:m.account})}>{kind==='jira'?'Review comment':'Review reply'}<I n="arrowRight" s={14}/></Btn></div>}
 </div></div>
 </>
}
