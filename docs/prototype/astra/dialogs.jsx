import {startMeeting} from './live'
import React,{useState} from 'react'
import {useDesk,Modal,Btn,Field,Badge,I} from './ui'
import {hosts,pages,people,accounts,appointments,visible,time,uid,niceDate} from './model'
import {Sources} from './sources'
import {Invite} from './meetings'
import {Settings} from './settings'
import {AccountAgent,AgentRoute,RepairAgent,RouteLine} from './agents'
import {canAct,execute,inspect,kindOf,replyAction,roles} from './mcp'
import {LinkTask,NewSession,UnlinkTask} from './groups'
import {ProjectPicker} from './project-ui'
import {NewWork} from './new-work'

function MailReview({name,account,mailId,text:body='',to:dest='',subject:header=''}){
 const {s,change,close,notify,show}=useDesk()
 const m=s.mail.find(m=>m.id===mailId)
 const [id,setId]=useState(account)
 const [to,setTo]=useState(m?people[m.who].email:dest)
 const [subject,setSubject]=useState(m?'Re: '+m.subject:header)
 const [text,setText]=useState(body)
 const [review,setReview]=useState(name==='send')
 const r=inspect(s,id,'mail')
 const [pin,setPin]=useState(r.version)
 const [replyCount]=useState(s.replies[mailId]?.length)
 const [releaseAtReview]=useState(s.release.passed)
 const [sourceText]=useState(s.drafts[mailId])
 const canSend=canAct(s,id,'mail','send',review?pin:r.version)
 const stale=mailId&&(!m||s.replies[mailId]?.length!==replyCount||s.drafts[mailId]!==sourceText||mailId==='ship'&&releaseAtReview!==s.release.passed)
 const valid=!stale&&!!text.trim()&&/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(to)&&subject.trim()&&canSend
 function next(){
  if(!valid)return
  if(!review){setPin(r.version);setReview(true);return}
  const item={id:uid(),account:id,subject,to,text}
  change(d=>{execute(d,{account:id,kind:'mail',action:'send',version:pin,item,mailId})})
  close();notify('Sent via '+r.name+' · Preview',()=>show('sent'),'View')
 }
 return <Modal title={review?'Review email':m?'Edit reply':'New email'} close={close} footer={<>
 <Btn onClick={()=>review?setReview(false):close()}>{review?'Back to edit':'Cancel'}</Btn><Btn kind="primary" disabled={!valid} onClick={next}>{review?'Send email':'Review email'}<I n={review?'send':'arrowRight'} s={14}/></Btn></>}>
 <div className="rows">
 {review?<><div className="reviewbox"><small>Sending from {accounts[id].name}</small><b>{accounts[id].address}</b></div>
 <RouteLine account={id} kind="mail" write={canSend}/><div><small>To {to}</small><h3>{subject}</h3></div><div className="multiline">{text}</div><p className="note"><I n="shield"/>This confirms one message. No real email will be sent.</p></>:<>
 <Field title="From"><select value={id} disabled={!!m} onChange={e=>setId(e.target.value)}>{Object.keys(accounts).filter(k=>s.access[k].mail).map(k=><option key={k} value={k}>{accounts[k].address}</option>)}</select></Field>
 <Field title="To"><input data-start type="email" value={to} readOnly={!!m} placeholder="maya@northstar.example" onChange={e=>setTo(e.target.value)}/></Field>
 <Field title="Subject"><input value={subject} onChange={e=>setSubject(e.target.value)} readOnly={!!m}/></Field>
 <Field title="Message"><textarea rows={6} value={text} onChange={e=>setText(e.target.value)} placeholder="Write a message…"/></Field></>}
 {stale&&<p className="warning">This conversation or its test results changed. Reopen the reply to review the latest version.</p>}
 {!canSend&&<p className="warning"> {s.prefs.shared.worker==='Read only'?'Worker access is read only in Geni settings.':!r.ready?'Your email agent is unavailable.':review&&r.version!==pin?'The agent changed. Go back and review again.':'This agent has read-only mail access. Choose a sending agent in Settings.'}</p>}
 </div></Modal>
}
function ChannelReview({mailId,account,kind,channel,text}){
 const {s,change,close,notify}=useDesk()
 const m=s.inbox.find(m=>m.id===mailId&&m.kind===kind&&m.account===account&&m.channel===channel)
 const [version]=useState(inspect(s,account,kind).version)
 const [count]=useState(s.replies[mailId]?.length)
 const action=replyAction[kind]
 const ready=m&&s.drafts[mailId]===text&&s.replies[mailId]?.length===count&&canAct(s,account,kind,action,version)
 function confirm(){
  if(!ready)return
  const item={id:uid(),account,text,channel}
  change(d=>execute(d,{account,kind,action,version,item,mailId}))
  close();notify('Posted to '+channel+' · Preview')
 }
 return <Modal title={kind==='jira'?'Review Jira comment':'Review Slack reply'} close={close} footer={<>
 <Btn onClick={close}>Back to edit</Btn><Btn kind="primary" disabled={!ready} onClick={confirm}>{kind==='jira'?'Add comment':'Post reply'}</Btn></>}>
 <div className="rows">
 <div className="reviewbox"><small>{accounts[account].name} · {roles[kind]}</small><b>{channel} · {m?.subject}</b></div>
 {ready?<><RouteLine account={account} kind={kind} write/><div className="multiline">{text}</div>
 <p className="note"><I n="shield"/>Only this {kind==='jira'?'issue':'thread'} will receive your message. Preview only.</p></>:
 <p className="warning">{s.prefs.shared.worker==='Read only'?'Worker access is read only in Geni settings.':'The connection, draft or conversation changed. Check the current thread before posting.'}</p>}
 </div></Modal>
}
function Palette(){
 const {s,device,go,ask,show,close}=useDesk()
 const [q,set]=useState(''),[idx,highlight]=useState(0)
 const items=[
  ['geniSpark','Ask Geni','Alt G',()=>ask()],
  ['plus','New task','Tasks',()=>show('newTask')],
  ['terminal','New terminal','Shell',()=>show('newSession',{plain:true})],
  ['bot','Start agent','Sessions',()=>show('newSession')],
  ['calendar2','Find a meeting time','Meetings',()=>ask('Find an available time',{intent:'schedule',account:'work'})],
  ['plug','Choose inbox and calendar agents','MCP',()=>ask('Connect my inbox and calendar',{intent:'connect',feature:'both'})],
  ['usage','Agent usage','All devices',()=>show('usage')],
  ['settings','Settings','Preferences',()=>show('settings')],
  ['mail','Sent messages','Inbox',()=>show('sent')],
  ['keyboard','Keyboard shortcuts','Guide',()=>show('commands')],
  ...pages.map(([id,label,icon],i)=>[icon,'Open '+label,'Alt '+(i+1),()=>go(id)]),
  ...s.sessions.filter(e=>visible(s,device,e.host)).map(x=>['terminal',x.title+' · '+x.tool,hosts[x.host].name,()=>go('agents',x.id)]),
  ...s.tasks.filter(e=>visible(s,device,e.host)).map(t=>['tasks',t.title,hosts[t.host].name,()=>s.prefs[device].taskView==='Terminal'&&t.agent?go('agents',t.agent,{paneId:s.sessions.find(x=>x.id===t.agent)?.tabs[0].id}):go('tasks',t.id)]),
  ...s.inbox.map(m=>[kindOf(m),m.subject,(m.channel||'Email')+' · '+people[m.who].name,()=>go('inbox',m.id)]),
  ...appointments(s).map(e=>['calendar2',e.title,niceDate(e.day),()=>go('meetings',e.id)])
 ].filter(([icon,name,detail])=>(name+' '+detail).toLowerCase().includes(q.toLowerCase()))
 const choose=index=>{highlight(index);document.getElementById('suggest-'+device+'-'+index)?.scrollIntoView({block:'nearest'})}
 return <Modal title="Search and commands" close={close} className="palette">
 <label className="inline-search"><I n="search"/><input aria-label="Find commands, tasks, people or sessions" data-start placeholder="Find a command, task, person or session…" value={q} onChange={e=>{set(e.target.value);highlight(0)}} onKeyDown={e=>{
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
 if(name==='newSession')return <NewSession {...d}/>
 if(name==='linkTask')return <LinkTask {...d}/>
 if(name==='unlinkTask')return <UnlinkTask {...d}/>
 if(name==='folders')return <ProjectPicker {...d}/>
 if(name==='settings')return <Settings {...d}/>
 if(name==='usage'||name==='commands')return <Settings tab={name==='usage'?'usage':'keys'}/>
 if(name==='accountAgent')return <AccountAgent {...d}/>
 if(name==='agentRoute')return <AgentRoute {...d}/>
 if(name==='repairAgent')return <RepairAgent {...d}/>
 if(name==='palette')return <Palette/>
 if(name==='sources')return <Sources {...d}/>
 if(name==='invite')return <Invite {...d}/>
 if(['newTask','linkAgent'].includes(name))return <NewWork {...d}/>
 if(['send','compose'].includes(name))return <MailReview {...d}/>
 if(name==='post')return <ChannelReview {...d}/>
 if(name==='sent')return <Modal title="Sent in preview" close={close}><div className="rows">{s.sent.some(m=>s.access[m.account].mail)?s.sent.filter(m=>s.access[m.account].mail).map(m=><div key={m.id} className="block"><Badge id={m.account}/><h3>{m.subject}</h3><small>To {m.to}</small><p className="multiline">{m.text}</p></div>):<p>No messages sent yet.</p>}</div></Modal>
 if(name==='snooze')return <Modal title="Snooze in Togle" close={close}><p>Move this conversation to Later on both devices. You can bring it back anytime.</p>
 {['Later today · 3 PM','Tomorrow · 9 AM','Next Monday · 9 AM'].map(label=><button key={label} className="g-result" onClick={()=>{change(next=>{next.snoozed[d.mailId]=label;delete next.handled[d.mailId]});notify('Snoozed until '+label,()=>change(next=>{delete next.snoozed[d.mailId];next.handled[d.mailId]=s.handled[d.mailId]}));close()}}><I n="clock"/><span className="grow">{label}</span><I n="right"/></button>)}</Modal>
 if(name==='notes'&&device==='phone')return null
 if(name==='notes'&&(!s.assistants.pc.enabled||!s.live.pc))return <Modal title="Live meeting" close={close}><p>Geni on Studio PC is unavailable.</p><Btn kind="soft" onClick={()=>show('settings',{tab:s.live.pc?'geni':'devices',host:'pc'})}>Check access</Btn></Modal>
 if(name==='notes')return <Modal title="Start live support?" close={close} footer={<><Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!!s.call} onClick={()=>{
  const now=Date.now()
  change(next=>startMeeting(next,d.event,device,now));openLive()
 }}>Start sample meeting</Btn></>}>
 <h3>{d.event.title}</h3><p>Live questions and private notes stay on this device. The recap and suggested follow-up appear on paired devices after you finish.</p>
 <p className="note"><I n="lock"/>Get everyone’s consent before transcribing a real call. This preview uses sample speech and keeps your microphone off.</p></Modal>
 return null
}
