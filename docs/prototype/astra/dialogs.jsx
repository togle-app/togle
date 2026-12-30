import {CheckReview} from './work-evidence.jsx'
import {AgentLevels} from './agent-levels.jsx'
import {acknowledgeCheck,undoCheckNotice,mailProof,sourceId} from './work-evidence.js'
import {ArchivedSession} from './explorer.jsx'
import {Builds} from './build-review.jsx'
import {PrivateQuestion} from './private-question.jsx'
import {Handoff} from './continuation.jsx'
import {ProjectRules} from './project-rules.jsx'
import {startMeeting,setMeetingAI,meetingStartProblem,meetingInput,meetingRelease} from './live'
import {serviceReady} from './plans'
import {CheckStatus} from './check-status.jsx'
import {RecentWork} from './setup'
import {AppReview,useSetup} from './app-control.jsx'
import {AppLab} from './app-lab.jsx'
import {NoticeList} from './geni-notices.jsx'
import {SessionPermission} from './session-permission.jsx'
import {AssistantReview} from './assistant-review.jsx'
import {Evidence,FollowChoice,AwayRequest} from './release-evidence'
import {followSuggested,reminderKey,suggestedReminder,threadReminder,reminderMinute} from './follow-up'
import {releaseState} from './attention'
import {refreshReply,replyGate,setReplyDraft} from './release-drafts'
import React,{useState} from 'react'
import {useDesk,Modal,Btn,Field,Badge,I,Toggle} from './ui'
import {pages,people,accounts,appointments,visible,time,uid,niceDate} from './model'
import {Sources} from './sources'
import {Invite} from './meetings'
import {Settings} from './settings'
import {SourceTerminal,MailboxChange} from './source-recovery.jsx'
import {AccountAgent,AgentRoute,RepairAgent,RouteLine} from './agents'
import {canAct,dismissThreadReminder,execute,inspect,kindOf,replyAction,roles,writeReview} from './mcp'
import {LinkTask,UnlinkTask} from './groups'
import {NewWork} from './new-work'
import {VerifiedTeam,GoalDetails} from './goals.jsx'
import {SessionEditor,CommandReview} from './session-editor'
import {RoomSetup} from './team-chat.jsx'
import {sessionVisible} from './session-state.js'

function useReplyReminder(s,m,text){
 const {device,v,navigate}=useDesk()
 if(!m||m.summaryOnly)return {}
 const route=writeReview(s,device,m.account,kindOf(m))
 const release=m.id==='ship'
 const key=release?'ship':reminderKey(s,m)
 if(!route||!key)return {}
 const saved=threadReminder(s,m)
 // Keep the person's choice on this screen through Back to edit, including
 // channel reviews that close the dialog. It never schedules work or grants
 // approval. A different request, account or sent reply starts a new review.
 const scope=JSON.stringify([route,key,sourceId(m),s.replies[m.id]?.length||0,
  release?[!!s.release.watch,!!s.release.followUp]:saved?.version])
 const choice=v.reminderChoices?.[m.id]
 const picked=choice?.scope===scope?choice:null
 function set(value){
  navigate(prev=>({reminderChoices:{...prev.reminderChoices,[m.id]:{scope,...value}}}))
 }
 if(release)return {on:picked?.on,choose:on=>set({on})}
 const hint=suggestedReminder(s,m,text)
 const finalReply=saved&&!hint.promise&&mailProof(s,m)?.draft===text
 const on=picked?.on??(!finalReply&&hint.on),at=picked?.raw!=null?picked.at:hint.at
 const clock=minute=>String(Math.floor(minute/60)).padStart(2,'0')+':'+String(minute%60).padStart(2,'0')
 const value=picked?.raw??(at==null?'':clock(at))
 const control=<section className="follow-choice">
  <div className="row wrap">
   <label className="inline grow"><input type="checkbox" checked={on} onChange={e=>set({on:e.target.checked,raw:picked?.raw,at})}/>Follow up today</label>
   {on&&<input type="time" aria-label="Reminder time" placeholder="HH:MM" required value={value} onChange={e=>set({on,raw:e.target.value,at:reminderMinute(e.target.value)})}/>}
  </div>
  {on&&hint.deadline&&at>hint.deadline?<div className="row wrap late-reminder">
   <span className="grow" role="status">Your reply promises an update by {time(hint.deadline)}.</span>
   <Btn kind="soft" onClick={()=>set({on:true,at:hint.at,raw:clock(hint.at)})}>Use {time(hint.at)}</Btn>
  </div>:on?<small>{hint.deadline?'You promised an update by '+time(hint.deadline)+'. ':''}{at==null?'Choose a time.':at<=(s.previewTime||555)?'Keep in Today for review.':'Remind me at '+time(at)+'.'} No new checks will start.</small>:
   saved&&<small>This reply will finish the follow-up. The task stays unchanged.</small>}
 </section>
 return {control,invalid:on&&at==null,reminder:on?at:saved?null:undefined}
}
function MailReview({name,account,mailId,text:body='',to:dest='',subject:header=''}){
 const {s,device,change,close,notify,show,go}=useDesk()
 const m=s.mail.find(m=>m.id===mailId&&m.account===account&&!m.summaryOnly)
 const [id,setId]=useState(account)
 const composeKey=sender=>device+':compose:'+sender
 const fresh=sender=>s.composeDrafts?.[composeKey(sender)]||{to:dest,subject:header,text:body}
 const [to,setTo]=useState(m?people[m.who].email:fresh(id).to)
 const [subject,setSubject]=useState(m?'Re: '+m.subject:fresh(id).subject)
 const [text,setText]=useState(m?body:fresh(id).text)
 const saved=!mailId&&s.composeDrafts?.[composeKey(id)]
 function saveCompose(field,value){
  const draft={to,subject,text,[field]:value,scope:current}
  change(d=>{
   if(!current||writeReview(d,device,id,'mail')!==current)return
   const key=composeKey(id)
   if(draft.to||draft.subject||draft.text)(d.composeDrafts??={})[key]=draft
   else if(d.composeDrafts)delete d.composeDrafts[key]
  })
 }
 function switchFrom(sender){
  const next=fresh(sender)
  setId(sender);setTo(next.to);setSubject(next.subject);setText(next.text)
  reject(false)
 }
 const [review,setReview]=useState(name==='send')
 const r=inspect(s,id,'mail')
 const current=writeReview(s,device,id,'mail',mailId)
 const [pin,setPin]=useState({version:r.version,review:current})
 const [rejected,reject]=useState(false)
 const [replyCount]=useState(s.replies[mailId]?.length)
 const [releaseAtReview,setReleaseAtReview]=useState(s.release.version)
 const [decision,setDecision]=useState(null)
 const [initialWatch,setInitialWatch]=useState(!!s.release.watch)
 const check=mailId==='ship'&&releaseState(s,device)
 const later=useReplyReminder(s,m,text)
 const follow=later.on??followSuggested(check,text)
 const gate=mailId==='ship'&&replyGate(s,check,text,releaseAtReview,decision?.text===text)
 const [sourceText,setSourceText]=useState(s.drafts[mailId])
 if(!current||mailId&&!m)return <Modal title="Email unavailable" close={close} footer={<Btn kind="soft" onClick={close}>Close</Btn>}>
  <p role="alert">This email is no longer available here. Check the original computer and Inbox access before starting a new review.</p>
 </Modal>
 const changed=review&&current!==pin.review
 const canSend=!changed&&!rejected&&canAct(s,id,'mail','send',review?pin.version:r.version)
 const stale=mailId&&(!m||s.replies[mailId]?.length!==replyCount||s.drafts[mailId]!==sourceText)
 const watchChanged=mailId==='ship'&&initialWatch!==!!s.release.watch&&!gate?.changed
 const valid=!stale&&!watchChanged&&!gate?.changed&&(!review||!gate?.blocked)&&!!text.trim()&&/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(to)&&subject.trim()&&canSend
 function edit(value){
  if(stale||gate?.changed)return
  setText(value)
  if(mailId){
   setSourceText(value)
   change(d=>setReplyDraft(d,mailId,value,decision?.latest?check?.version:undefined,check?.reply?.split('\n\n')[1]))
  }else saveCompose('text',value)
  setDecision(null)
 }
 function next(){
  if(!valid||review&&later.invalid)return
  if(!review){setPin({version:r.version,review:current});setReview(true);return}
  const item={id:uid(),account:id,subject,to,text}
  const sent=change(d=>execute(d,{device,account:id,kind:'mail',action:'send',...pin,item,mailId,follow,reminder:later.reminder,evidence:releaseAtReview,watchAtReview:initialWatch}))
  if(!sent){reject(true);return}
  close();notify('Sent via '+r.tool.name+' · Preview',()=>show('sent'),'View')
 }
 return <Modal title={review?'Review email':m?'Edit reply':'New email'} close={close} footer={<>
 <Btn onClick={()=>review?setReview(false):close()}>{review?'Back to edit':'Cancel'}</Btn><Btn kind="primary" disabled={!valid||review&&later.invalid} onClick={next}>{review?'Send email':'Review email'}<I n={review?'send':'arrowRight'} s={14}/></Btn></>}>
 <div className="rows">
 {review?<><div className="reviewbox"><small>Sending from {accounts[id].name}</small><b>{accounts[id].address}</b></div>
 <RouteLine account={id} kind="mail" write={canSend}/><div><small>To {to}</small><h3>{subject}</h3></div><div className="multiline">{text}</div><p className="note"><I n="shield"/>This confirms one message. No real email will be sent.</p></>:<>
 <Field title="From"><select value={id} disabled={!!m} onChange={e=>switchFrom(e.target.value)}>{Object.keys(accounts).filter(k=>writeReview(s,device,k,'mail')).map(k=><option key={k} value={k}>{accounts[k].address}{s.composeDrafts?.[composeKey(k)]?' · Draft':''}</option>)}</select></Field>
 <Field title="To"><input data-start type="email" value={to} readOnly={!!m} placeholder="maya@northstar.example" onChange={e=>{setTo(e.target.value);saveCompose('to',e.target.value)}}/></Field>
 <Field title="Subject"><input value={subject} onChange={e=>{setSubject(e.target.value);saveCompose('subject',e.target.value)}} readOnly={!!m}/></Field>
 <Field title="Message"><textarea rows={6} value={text} disabled={stale||gate?.changed} onChange={e=>edit(e.target.value)} placeholder="Write a message…"/></Field>{saved&&<small role="status">Draft saved for {accounts[id].name} on this device.</small>}</>}
 {mailId==='csv'&&s.stagingRequest&&<p className="note">Friday release · New York on staging · {s.release.revision}. This asks for a recheck. Local tests do not verify staging.</p>}
 {check?.deployment&&review&&<p className="note"><I n="branch" s={15}/>Deployment report · {check.deployment.reported||'No revision'} · {check.deployment.title}</p>}
 {mailId==='ship'&&review&&!stale&&!gate?.blocked&&!watchChanged&&<FollowChoice on={follow} set={later.choose}/>}
 {review&&!stale&&later.control}
 {check&&review&&<button className="review-evidence" aria-label="Open staging terminal" onClick={()=>go('agents',check.session.id,{terminalOnly:true})}>
  <I n={check.online?'terminal':'offline'} s={15}/><span>{check.online?'Staging':'Last known · '+check.checkedAt} · {s.devices[check.task.host].name} · {check.observed} · {s.release.passed}/{s.release.total} checks</span><I n="arrowNE" s={14}/>
 </button>}
 {stale?<p role="alert" className="warning">This conversation changed. Reopen the reply to review the latest version.</p>:
 gate?.changed||watchChanged?<div role="alert" className="warning rows">{watchChanged?'The watch changed during review.':'The release evidence changed during review.'} Check the latest result before sending.
  <Btn autoFocus kind="soft" onClick={()=>{setReleaseAtReview(s.release.version);setDecision(null);setInitialWatch(!!s.release.watch)}}>Review updated result</Btn></div>:
 gate?.offline?<p role="alert" className="warning">The release result can’t be verified right now. Your draft is saved. Check the release task before sending it.</p>:
 decision&&check&&review?<div className="row wrap review-choice" role="status">
  <span className="grow">{decision.latest?'Using the latest result':'Keeping your wording'}</span>
  <Btn autoFocus kind="text" onClick={()=>{setText(decision.original);setDecision(null)}}>{decision.latest?'Restore wording':'Compare again'}</Btn>
 </div>:
 gate?.outdated&&review?<div className="warning rows" role="alert">
  <p>The result changed after this draft was written. Check the wording before sending.</p>
  <div className="row wrap">
   <Btn autoFocus kind="soft" onClick={()=>{const next=refreshReply(s,check,text);setDecision({text:next.text,original:text,latest:true});setText(next.text)}}>{refreshReply(s,check,text).exact?'Use latest result':'Preview new reply'}</Btn>
   <Btn kind="outline" onClick={()=>setDecision({text,original:text})}>Keep my wording</Btn>
  </div>
 </div>:null}
 {!canSend&&!stale&&<p className="warning" role="alert">{rejected?'Nothing was sent. Reopen this message to review it again.':changed?'The agent or phone access changed. Go back and review again.':s.prefs.shared.worker==='Read only'?'Worker access is read only in Geni settings.':'This agent has read-only mail access. Choose a sending agent in Settings.'}</p>}
 </div></Modal>
}
function ChannelReview({mailId,account,kind,channel,text}){
 const {s,device,change,close,notify}=useDesk()
 const m=s.inbox.find(m=>m.id===mailId&&m.kind===kind&&m.account===account&&m.channel===channel&&!m.summaryOnly)
 const current=writeReview(s,device,account,kind,mailId)
 const [review]=useState(current)
 const [rejected,reject]=useState(false)
 const [version]=useState(inspect(s,account,kind).version)
 const [count]=useState(s.replies[mailId]?.length)
 const later=useReplyReminder(s,m,text)
 if(!m||!current)return <Modal title="Conversation unavailable" close={close} footer={<Btn kind="soft" onClick={close}>Close</Btn>}>
  <p role="alert">The source is no longer available here. Restore access and review the conversation again before posting.</p>
 </Modal>
 const action=replyAction[kind]
 const ready=!rejected&&review===current&&s.drafts[mailId]===text&&s.replies[mailId]?.length===count&&canAct(s,account,kind,action,version)
 function confirm(){
  if(!ready||later.invalid)return
  const item={id:uid(),account,text,channel}
  const posted=change(d=>execute(d,{device,account,kind,action,version,item,mailId,review,reminder:later.reminder}))
  if(!posted){reject(true);return}
  close();notify('Posted to '+channel+' · Preview')
 }
 return <Modal title={kind==='jira'?'Review Jira comment':'Review Slack reply'} close={close} footer={<>
 <Btn onClick={close}>Back to edit</Btn><Btn kind="primary" disabled={!ready||later.invalid} onClick={confirm}>{kind==='jira'?'Add comment':'Post reply'}</Btn></>}>
 <div className="rows">
 <div className="reviewbox"><small>{accounts[account].name} · {roles[kind]}</small><b>{channel} · {m?.subject}</b></div>
 {ready?<><RouteLine account={account} kind={kind} write/><div className="multiline">{text}</div>
 {s.keptWording?.[mailId]&&<div role="alert" className="warning">You kept your wording. Compare it with the latest check before posting. {mailProof(s,m,device)?.summary}</div>}
 {later.control}
 <p className="note"><I n="shield"/>Only this {kind==='jira'?'issue':'thread'} will receive your message. Preview only.</p></>:
 <p className="warning">{s.prefs.shared.worker==='Read only'?'Worker access is read only in Geni settings.':'The connection, draft or conversation changed. Check the current thread before posting.'}</p>}
 </div></Modal>
}
function Palette(){
 const setup=useSetup()
 const {s,device,go,ask,show,close,browseGeni}=useDesk()
 const [q,set]=useState(''),[idx,highlight]=useState(0)
 const items=[
  ['geniSpark','Ask Geni','Alt G',()=>ask()],
  ['history','Conversation history','Ask Geni → History',()=>browseGeni()],
  ['plus','New task','Tasks',()=>show('newTask')],
  ['terminal','New terminal','Shell',()=>show('newSession',{plain:true})],
  ['bot','Start agent','Sessions',()=>show('newSession')],
  ...(device==='desk'?[['bot','Set up agents','Profiles',()=>setup()]]:[]),
  ['calendar2','Find a meeting time','Meetings',()=>ask('Find an available time',{intent:'schedule',account:'work'})],
  ['plug','Choose inbox and calendar agents','MCP',()=>ask('Connect my inbox and calendar',{intent:'connect',feature:'both'})],
  ['usage','Agent usage','All devices',()=>show('usage')],
  ['settings','Settings','Preferences',()=>show('settings')],
  ['mail','Sent messages','Inbox',()=>show('sent')],
  ['keyboard','Keyboard shortcuts','Guide',()=>show('commands')],
  ...pages.map(([id,label,icon],i)=>[icon,'Open '+label,'Alt '+(i+1),()=>go(id)]),
  ...(device==='desk'?[['team','New team','Teams',()=>show('roomSetup')]]:[]),
  ...(s.rooms||[]).map(r=>['hash','#'+r.name,'Teams',()=>go('rooms',r.id)]),
  ...s.sessions.filter(e=>sessionVisible(s,device,e)).map(x=>['terminal',x.title+' · '+x.tool,s.devices[x.host].name,()=>go('agents',x.id)]),
  ...s.tasks.filter(e=>visible(s,device,e.host)).map(t=>['tasks',t.title,s.devices[t.host].name,()=>go('tasks',t.id)]),
  ...s.inbox.map(m=>[kindOf(m),m.subject,(m.channel||'Email')+' · '+people[m.who].name,()=>go('inbox',m.id)]),
  ...appointments(s).map(e=>['calendar2',e.title,niceDate(e.day),()=>go('meetings',e.id)])
 ].filter(([icon,name,detail])=>(name+' '+detail).toLowerCase().includes(q.toLowerCase()))
 const choose=index=>{highlight(index);document.getElementById('suggest-'+device+'-'+index)?.scrollIntoView({block:'nearest'})}
 return <Modal title="Search and commands" close={close} className="palette">
 <label className="inline-search"><I n="search"/><input aria-label="Find commands, teams, tasks, people or sessions" data-start placeholder="Find a command, team, task, person or session…" value={q} onChange={e=>{set(e.target.value);highlight(0)}} onKeyDown={e=>{
   if(e.key==='Enter'){e.preventDefault();if(items[idx])items[idx][3]();else ask(q)}
   if(items.length&&['ArrowUp','ArrowDown'].includes(e.key)){e.preventDefault();choose((idx+(e.key==='ArrowUp'?-1:1)+items.length)%items.length)}
 }}/></label>
 <div className="scroller commandlist">
 {items.map(([icon,name,detail,fn],i)=><button id={'suggest-'+device+'-'+i} className={'row '+(i===idx?'selected':'')} key={i+name} onClick={fn} onMouseMove={()=>highlight(i)}><I n={icon}/><span className="grow ellipsis">{name}</span><small>{detail}</small></button>)}
 {!items.length&&<button onClick={()=>ask(q)}><I n="geniSpark"/>Ask Geni about “{q}”</button>}
 </div></Modal>
}
export function Dialogs(){
 const {s,dialog:d,change,close,show,notify,device,go,openLive}=useDesk()
 const {name}=d
 if(name==='appReview')return <AppReview {...d}/>
 if(name==='appLab')return <AppLab {...d}/>
 if(name==='workCheck')return <CheckReview {...d}/>
 if(name==='handoff')return <Handoff/>
 if(name==='privateQuestion')return <PrivateQuestion {...d}/>
 if(name==='builds')return <Builds {...d}/>
 if(name==='rules')return <ProjectRules {...d}/>
 if(name==='agentLevels')return <AgentLevels {...d}/>
 if(name==='evidence')return <Evidence {...d}/>
 if(name==='recentWork')return <RecentWork/>
 if(name==='archivedSession')return <ArchivedSession {...d}/>
 if(name==='mailboxChange')return <MailboxChange {...d}/>
 if(name==='awayRequest')return <AwayRequest/>
 if(name==='finishThread')return <Modal title="Finish this follow-up?" close={close} footer={<>
  <Btn onClick={close}>Keep in Today</Btn>
  <Btn kind="primary" onClick={()=>{
   const done=change(next=>{
    const row=d.reminder
    if(!row||!d.review||d.review!==writeReview(next,device,row.account,row.kind,row.thread))return false
    if(!dismissThreadReminder(next,device,row,writeReview(next,device,row.account,row.kind)))return false
    next.handled[row.thread]=true
    acknowledgeCheck(next,row.thread)
    delete next.snoozed[row.thread]
    return true
   })
   close()
   if(!done)notify('The conversation changed. Review it again.')
  }}>Finish and mark handled</Btn>
 </>}><p>The reminder will leave Today. Your draft and any linked task stay in place.</p></Modal>
 if(name==='resolveFollow'&&(!s.inbox.some(m=>m.id==='ship'&&!m.summaryOnly)||d.review!==writeReview(s,device,'work','mail','ship')))return <Modal title="Follow-up changed" close={close}><p>Reopen the email before marking it handled.</p></Modal>
 if(name==='resolveFollow')return <Modal title="Finish this follow-up?" close={close} footer={<>
  <Btn onClick={close}>Keep in Today</Btn>
  <Btn kind="primary" onClick={()=>{
   change(next=>{if(d.review!==writeReview(next,device,'work','mail','ship'))return false;next.handled.ship=true;delete next.snoozed.ship;next.seen.ship=true;delete next.release.followUp;delete next.release.reminderDue;next.release.watch=null})
   close()
  }}>Finish and mark handled</Btn>
 </>}>
  <p>Marking Maya’s message handled removes this follow-up from Today and stops any watch. The release task keeps running. Your draft stays in Inbox.</p>
 </Modal>
 if(name==='commandReview')return <CommandReview {...d}/>
 if(name==='roomSetup')return d.verified?<VerifiedTeam {...d}/>:<RoomSetup {...d}/>
 if(name==='checkStatus')return <CheckStatus {...d}/>
 if(name==='notices')return <NoticeList {...d}/>
 if(name==='sessionPermission')return <SessionPermission {...d}/>
 if(name==='assistantReview')return <AssistantReview {...d}/>
 if(name==='goalDetails')return <GoalDetails {...d}/>
 if(name==='newSession')return <SessionEditor {...d} initialMode={d.plain?'terminal':'agent'}/>
 if(name==='linkTask')return <LinkTask {...d}/>
 if(name==='unlinkTask')return <UnlinkTask {...d}/>
 if(name==='settings')return <Settings {...d}/>
 if(name==='usage'||name==='commands')return <Settings tab={name==='usage'?'usage':'keys'}/>
 if(name==='accountAgent')return <AccountAgent {...d}/>
 if(name==='agentRoute')return <AgentRoute {...d}/>
 if(name==='sourceTerminal')return <SourceTerminal {...d}/>
 if(name==='repairAgent')return <RepairAgent {...d}/>
 if(name==='palette')return <Palette/>
 if(name==='sources')return <Sources {...d}/>
 if(name==='invite')return <Invite {...d}/>
 if(['newTask','linkAgent'].includes(name))return <NewWork {...d}/>
 if(['send','compose'].includes(name))return <MailReview {...d}/>
 if(name==='post')return <ChannelReview {...d}/>
 if(name==='sent')return <Modal title="Sent in preview" close={close}><div className="rows">{s.sent.some(m=>s.access[m.account].mail)?s.sent.filter(m=>s.access[m.account].mail).map(m=><div key={m.id} className="block"><Badge id={m.account}/><h3>{m.subject}</h3><small>To {m.to}</small><p className="multiline">{m.text}</p></div>):<p>No messages sent yet.</p>}</div></Modal>
 if(name==='snooze')return <Modal title="Snooze in Togle" close={close}><p>Move this conversation to Later on both devices. {d.mailId==='ship'&&(s.release.followUp||s.release.watch)?'Your follow-up stays in Today.':'You can bring it back anytime.'}</p>
 {['Later today · 3 PM','Tomorrow · 9 AM','Next Monday · 9 AM'].map(label=><button key={label} className="g-result" onClick={()=>{
  const seen=change(next=>{
   next.snoozed[d.mailId]=label
   delete next.handled[d.mailId]
   return acknowledgeCheck(next,d.mailId)
  })
  notify('Snoozed until '+label,()=>change(next=>{
   undoCheckNotice(next,d.mailId,seen)
   delete next.snoozed[d.mailId]
   next.handled[d.mailId]=s.handled[d.mailId]
  }))
  close()
 }}><I n="clock"/><span className="grow">{label}</span><I n="right"/></button>)}</Modal>
 if(name==='notes'&&device==='phone')return null
 const local=d.mode==='notes'
 if(name==='notes'&&!local&&!serviceReady(s))return <Modal title="Live answers unavailable" close={close}><p>You can still take notes, follow the transcript and get a recap.</p>
 <Btn kind="primary" onClick={()=>show('notes',{event:d.event,mode:'notes'})}>Start notes</Btn></Modal>
 if(name==='notes'&&(!local&&!s.assistants.pc.enabled||!s.live.pc))return <Modal title="Meeting unavailable" close={close}><p>{s.live.pc?'Enable Geni for live support.':'Reconnect your computer to start the meeting.'}</p><Btn kind="soft" onClick={()=>show('settings',{tab:s.live.pc?'geni':'devices',host:'pc'})}>Check access</Btn></Modal>
 if(name==='notes'&&!local&&!s.liveAI)return <Modal title="Connect live AI" close={close} footer={<><Btn onClick={close}>Cancel</Btn>
  <Btn icon="plug" kind="primary" onClick={()=>change(next=>setMeetingAI(next,device,true))}>Connect sample account</Btn></>}>
  <h3>{d.event.title}</h3><p>Live transcription and private answers use a connected OpenAI account. Your meeting prep stays in its own Geni conversation.</p>
  <p className="note"><I n="lock"/>This preview uses a sample account. No credentials or audio are collected.</p></Modal>
 const release=name==='notes'&&!local&&meetingRelease(s,d.event)
 const problem=name==='notes'&&meetingStartProblem(s,d.event,device,d.mode,d.release)
 if(name==='notes')return <Modal title={local?'Start meeting notes?':'Start live support?'} close={close} footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!!problem} onClick={()=>{
  if(problem)return
  const now=Date.now()
  if(change(next=>startMeeting(next,d.event,device,now,d.mode,d.release)))openLive()
 }}>Start sample meeting</Btn></>}>
 {problem&&<p className="warning" role="alert">{problem}</p>}
 <h3>{d.event.title}</h3>
 {local?<p>Follow the transcript and take private notes on this computer. Live AI stays off.</p>:<>
  <p className="inline"><I n="mic" s={16}/>{s.liveAI.name} · {s.liveAI.label} · Live support only</p>
  <p>Live questions and private notes stay on this device.</p>
  {release&&<div className="block"><div className="row"><b className="grow">Use Friday release checks</b>
   <Toggle label="Use Friday release checks" on={d.release===release.key} onChange={on=>show('notes',{event:d.event,mode:'live',release:on?release.key:''})}/></div>
   <small>Include the latest permitted result in private answers about the release. It stays out of the shared recap.</small></div>}
 </>}
 <p>{d.event.adhoc?'The recap and suggested follow-up stay on this computer.':'After you finish, you can review the recap and suggested follow-up. Paired devices with access to this event can see both.'}</p>
 <p>Input · {meetingInput(s)}{meetingInput(s)==='Togle Microphone'&&' · Studio Replay stays off'}</p>
 <p className="note"><I n="lock"/>Get everyone’s consent before transcribing a real call. This preview uses sample speech and keeps your microphone off.</p></Modal>
 return null
}
