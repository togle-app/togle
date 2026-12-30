import {restoreReplyDraft} from './release-drafts.js'
import {answered} from './follow-up.js'
import {taskView,taskTabs,scheduleState,scheduleTiming} from './task-views.js'
import {taskStatus} from './goal-access.js'
import {taskScope,assistantProfile,clearConversation,clearTransient,conversation,conversationKey,conversationReview,geniAccess,geniHost,historyShared,postToGeni} from './host-geni'
import {LiveMeeting} from './live.jsx'
import {sessionVisible,sessionStatus} from './session-state.js'
import {NoticeLinks} from './geni-notices.jsx'
import {workCounts} from './geni-notices.js'
import {jobVisible,scheduleFromText} from './scheduled-job.js'
import {requestWork,stopWork} from './automatic-tasks.js'
import {checksAccess} from './task-checks.js'
import {SourceNotice} from './source-recovery.jsx'
import React,{useEffect,useLayoutEffect,useRef,useState} from 'react'
import {computers,appointments,accounts,uid,visible,time,people,niceDate,scheduleDefaults} from './model'
import {useDesk,Btn,Orb,I,Seg,Avatar,Dot,Choice,Badge,Status,Host} from './ui'
import {TimeSuggestions,useMonitorRequest} from './inbox'
import {briefFor,PhoneBrief} from './meetings'
import {mailGroup,releaseState,attention,dependencies,watchRelease} from './attention'
import {Connection,RoutinePlan,LaunchPlan} from './setup'
import {useSetup} from './app-control.jsx'
import {teamDestination,teamWork} from './team-entry.js'
import {setupIntent} from './app-setup.js'

import {iconFor,inboxKinds,kindOf,roles,postThread,threadRef,openThread,findThread,validThread,prepareBrief,briefStatus} from './mcp'
import {AgentSummary} from './agents'
import {routeText,nextBrief,replyChoices} from './intents'
import {normalCommand,expandSkill,taskRequest} from './assistant-commands.js'
import {setReplyDraft} from './release-drafts'
import {goalVisible,isReleaseRequest,releaseGoal,releasePrompt} from './goals.js'
import {conflict,times,range} from './model'
import {areaContext,areaNames,areaReport} from './account-scope.js'

export function Geni({hidden}){
 const setup=useSetup()
 const requestMonitor=useMonitorRequest()
 const {s,v,device,narrow,request,setRequest,plan,taskManager,geni,setGeni,geniMode,setGeniMode,browseGeni,show,go,notify,change,sourceRef,setSourceRef,currentThread,areaOverride,setAreaOverride,showAccount,accountPane,backFromAccount,locations,run}=useDesk()
 const phone=device==='phone'
 const scoped=!!sourceRef
 const areaPage=areaOverride||v.page
 const areaName=areaNames[areaPage]
 const selectedAccount=areaOverride?'all':areaPage==='meetings'?v.calScope:v.scope
 const selectedSource=!areaOverride&&areaPage==='inbox'&&inboxKinds.includes(v.source)?v.source:'all'
 const area=!scoped&&areaName?areaContext(s,device,areaPage,selectedAccount,selectedSource):null
 const areaLabel=area&&[areaName,selectedAccount==='all'?'All accounts':accounts[selectedAccount].name,roles[selectedSource]].filter(Boolean).join(' · ')
 const backLabel=accountPane?.item?'Back to '+accounts[accountPane.recipient.account].name+' agent':areaName?'Back to '+areaName:'Main Geni'
 const backFromItem=accountPane?.item?backFromAccount:()=>setSourceRef(null)
 const host=sourceRef?.host||geniHost(s,device)
 const prefs=s.assistants[host]
 const access=scoped?(validThread(s,device,sourceRef)?'online':'unavailable'):geniAccess(s,device)
 const enabled=access==='online'
 const meeting=!phone&&geniMode==='meeting'
 const active=s.call?.device===device
 const inTasks=!scoped&&!area&&!meeting&&v.page==='tasks'
 const taskArea=inTasks&&v.taskTab!=='all'
 const chatTab=inTasks&&(taskManager||taskArea)?v.taskTab:undefined
 const scope=area||taskScope(chatTab)
 const taskLocation=chatTab==='all'?'All tasks':taskTabs[chatTab]?.label
 const filterName=v.host==='all'?'All devices':s.devices[v.host]?.name
 const taskList=inTasks&&geni&&!hidden?taskView(s,device,v):null
 const selected=!narrow||v.detail?taskList?.current:null
 const key=sourceRef?.key||conversationKey(s,device,host,scope)
 const temporary=phone&&!scoped&&!historyShared(s,device,host)
 const [drafts,save]=useState({})
 const draft=drafts[key]||''
 const setDraft=value=>save(old=>({...old,[key]:value}))
 const [review,setReview]=useState(null)
 const decision=review?.key===key&&!meeting&&!scoped?review:null
 useEffect(()=>{setReview(null)},[key,meeting,geni])
 useEffect(()=>{
  if(!phone||!Number.isFinite(s.temporaryExpiry))return
  const timer=setTimeout(()=>change(d=>clearTransient(d)),Math.max(0,s.temporaryExpiry-Date.now())+1)
  return ()=>clearTimeout(timer)
 },[phone,s.temporaryExpiry,change])
 function switchHost(target,discard=false){
  if(!phone||scoped||!s.assistants[target])return
  if(target===host){setReview(null);return}
  if(!discard&&draft.trim()){setReview({key,target});return}
  if(discard)setDraft('')
  setReview(null)
  change(d=>{if(geniHost(d,device)===host&&conversationKey(d,device,host,scope)===key)d.prefs.phone.geniHost=target})
 }
 function reviewClear(){
  if(!scoped&&!meeting&&enabled)setReview({key,history:conversationReview(s,device,Date.now(),scope)})
 }
 function confirmClear(){
  if(!decision?.history)return
  change(d=>clearConversation(d,device,host,decision.history,Date.now(),scope))
  setReview(null)
 }
 const stored=scoped&&enabled?findThread(s,sourceRef):null
 const thread=scoped?stored?.turns||[]:conversation(s,device,Date.now(),scope)
 const [global,setGlobal]=useState(false)
 const page=sourceRef?.page||areaPage
 const item=s.inbox.find(m=>m.id===(scoped?sourceRef.id:v.mailId))
 const event=appointments(s).find(e=>e.id===(scoped?sourceRef.id:v.eventId))
 const onPhoneTask=phone&&!scoped&&!area&&v.page==='tasks'&&v.taskTab==='all'&&v.detail&&s.tasks.some(t=>t.id===v.taskId&&t.host==='phone')
 const filteredTasks=inTasks&&(onPhoneTask||v.host==='phone'||!!v.taskQuery?.trim())
 const task=inTasks&&!taskManager&&v.taskTab==='all'&&selected?.host!=='phone'?selected:null
 const session=s.sessions.find(e=>e.id===v.agentId&&sessionVisible(s,device,e))
 const textRef=useRef(null),scroll=useRef(null)
 let local=scoped?sourceRef.title:page==='agents'?session?.title:page==='tasks'?task?.title:''
 if(!scoped&&(narrow&&!v.detail||page==='tasks'&&v.taskTab!=='all'))local=''
 const candidate=areaOverride?null:currentThread()
 const context=validThread(s,device,candidate)?candidate:null
 const cli=assistantProfile(s,host)
 function flipPin(){
  change(d=>{
   if(!validThread(d,device,sourceRef))return
   const t=openThread(d,sourceRef)
   t.pinned=!t.pinned
  })
 }
 const last=thread.at(-1)
 // A message or event has its own history. It cannot post to the default chat.
 const useLocal=scoped||!!local&&!global
 const first=!phone&&plan&&!request&&!Object.values(s.bindings).some(b=>Object.values(b).some(Boolean))
 const fresh=!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean))
 function append(text,opts={},typedDraft){
  if(!enabled||!text.trim())return
  if(!scoped&&!meeting&&!area&&!opts.intent&&device==='desk'){
   const route=routeText(text)
   const input=teamDestination(s,device,text,route.account)
   const goal=!input&&route.intent==='goal'&&!isReleaseRequest(text)&&!normalCommand(text,device)
   if(input||goal){
    if(typedDraft)setDraft(typedDraft)
    return show('roomSetup',{...(input||teamWork(text)),account:route.account,onSaved:()=>{
     if(typedDraft)setDraft('')
     setGeni(false)
    }})
   }
  }
  const agents=!scoped&&!meeting&&!area&&!opts.intent&&setupIntent(text)
  if(agents){
   if(typedDraft)setDraft(typedDraft)
   return setup(agents,()=>{if(typedDraft)setDraft('')})
  }
  const parsed=!scoped&&!meeting&&!opts.intent&&normalCommand(text,device)
  // Requests in Inbox and Calendar stay with their own coordinator.
  const cmd=area&&['job','checks','monitor'].includes(parsed?.kind)?null:parsed
  if(cmd?.kind==='monitor'){
   if(!requestMonitor()&&typedDraft)setDraft(typedDraft)
   return
  }
  function taskReply(intent){
   const itemId=intent==='taskExplain'?opts.itemId||selected?.id:undefined
   change(d=>postToGeni(d,device,host,{id:uid(),text,intent,itemId,taskTab:chatTab},Date.now(),key))
  }
  const create=scoped&&sourceRef.kind!=='cal'?taskRequest(text):cmd?.kind==='newTask'?cmd:null
  if(create||scoped&&sourceRef.kind!=='cal'&&(opts.intent||routeText(text,'inbox').intent)==='newTask'){
   const account=scoped?sourceRef.account:area?.account
   if(account&&account!=='all'&&create?.account&&create.account!==account){
    notify('Choose the matching account to create this task.')
    setDraft(text)
    return
   }
   // A review can be cancelled or closed with Escape. Keep the original
   // request in its own conversation until the task is actually saved.
   if(typedDraft)setDraft(typedDraft)
   return show('newTask',{initialTitle:create?.title,initialAccount:create?.account||(account!=='all'?account:undefined),
    onSaved:typedDraft?()=>setDraft(''):undefined,
    mailId:scoped?sourceRef.id:undefined,host:inTasks&&v.host!=='all'?v.host:undefined})
  }
  if((taskArea||filteredTasks&&!cmd?.single)&&cmd?.kind==='checks'&&!cmd.stop&&cmd.cadence!=='off')return taskReply('taskGuard')
  if(inTasks&&(v.host==='phone'||onPhoneTask)&&cmd?.kind==='job')return taskReply('taskGuard')
  if(!area&&(cmd?.kind==='checks'||cmd?.kind==='job')){
   const timing=cmd.kind==='job'
   const target=v.page==='tasks'&&v.host!=='all'&&v.host!=='phone'?v.host:undefined
   const options={locations,host:target,taskId:useLocal&&page==='tasks'?task?.id:undefined}
   const result=change(d=>{
    if(geniAccess(d,device)!=='online'||conversationKey(d,device,host,scope)!==key)return
    const outcome=timing?scheduleFromText(d,device,cmd.text,options):
     cmd.cadence!=='off'&&(cmd.cadence||text.startsWith('/'))?{error:'Say “Work through my to-dos” to delegate the current tasks.'}:
     requestWork(d,device,cmd,options)
    // Store a receipt, never the private instructions or the agent prompt.
    const {delivery,...receipt}=outcome
    const schedule=timing&&outcome.jobId&&d.routines.find(r=>r.id===outcome.jobId)
    const label=timing?schedule?'Schedule “'+schedule.title+'”':'Schedule a task':text
    postToGeni(d,device,host,{id:uid(),text:label,intent:'automatic',taskTab:chatTab,receipt:{...receipt,from:device,membership:phone?d.membership.version:undefined}},Date.now(),key)
    return outcome
   })
   if(result?.delivery)run(result.delivery.taskId,result.delivery.text,undefined,result.delivery.groupId)
   if(timing&&result?.error)setDraft(cmd.text.replace(/^schedule (?:a |an )?(?:task|job|agent)\b[: ]*/i,'').trim())
   return
  }
  if(cmd?.kind==='sourceChecks')return show('checkStatus',{kind:cmd.service==='cal'?'calendar':'inbox',service:cmd.service,account:cmd.account||cli?.account,computer:cmd.computer})
  if(cmd?.kind==='page')return go(cmd.page,null,cmd.extra)
  if(cmd?.kind==='settings')return show('settings',{host,...cmd})
  if(cmd?.kind==='team')return show('roomSetup')
  if(cmd?.kind==='clear')return reviewClear()
  if(cmd?.kind==='answer')opts={...opts,intent:cmd.intent,filter:cmd.filter}
  else if(cmd)return show('assistantReview',{host,profile:prefs.profile,stage:setDraft,...cmd})
  if(inTasks&&!cmd&&!opts.intent){
   if(v.taskTab==='suggested'&&/\b(why|this suggestion|this idea)\b/i.test(text))return taskReply(selected?'taskExplain':'taskReview')
   if(v.taskTab==='scheduled'&&/\b(this schedule|this job|last run|did it run)\b/i.test(text))return taskReply(selected?'taskExplain':'taskReview')
   if(v.taskTab==='scheduled'&&/\b(next|upcoming|active)\b/i.test(text))return taskReply('taskUpcoming')
   if(taskArea&&/\b(suggestions?|suggested|tasks?|schedules?|scheduled|jobs?|routines?|review|runs?|paused)\b/i.test(text)||
    !taskArea&&/needs? (me|my attention)|review (my )?(tasks|to-dos)/i.test(text))return taskReply('taskReview')
  }
  if(inTasks&&['taskReview','taskExplain','taskUpcoming','taskGuard'].includes(opts.intent))return taskReply(opts.intent)
  const typed=routeText(text,useLocal||area?page:'global')
  if(scoped){
   const turn={id:uid(),text,...typed,...opts,account:sourceRef.account}
   delete turn.agentId
   delete turn.taskId
   delete turn.source
   if(sourceRef.kind==='cal'){
    turn.eventId=sourceRef.id
    delete turn.mailId
    if(!['move','brief'].includes(turn.intent))turn.intent='brief'
   }else{
    turn.mailId=sourceRef.id
    delete turn.eventId
    const calendarSetup=opts.intent==='connect'&&opts.feature==='cal'&&opts.resume==='schedule'
    if(!calendarSetup&&!['thread','reply','revise','newTask','schedule'].includes(turn.intent)&&!(turn.intent==='release'&&turn.mailId==='ship'))turn.intent='thread'
   }
   change(d=>postThread(d,device,sourceRef,turn))
   return
  }
  const o={id:uid(),text,...typed,
   mailId:useLocal&&v.page==='inbox'?item?.id:undefined,eventId:useLocal&&v.page==='meetings'?event?.id:undefined,agentId:useLocal&&v.page==='agents'?session?.id:undefined,taskId:useLocal&&v.page==='tasks'?task?.id:undefined,...opts}
  if(chatTab)o.taskTab=chatTab
  if(v.page==='agents'&&useLocal&&!o.paneId)o.paneId=v.paneId
  if(o.source&&o.mailId&&kindOf(s.inbox.find(m=>m.id===o.mailId))!==o.source)o.mailId=undefined
  if(o.account&&o.mailId&&s.inbox.find(m=>m.id===o.mailId)?.account!==o.account)o.mailId=undefined
  if(o.account&&o.eventId&&s.events.find(e=>e.id===o.eventId)?.account!==o.account)o.eventId=undefined
  if(!['schedule','move','thread','reply','revise','newTask'].includes(o.intent)&&!opts.mailId)o.mailId=undefined
  if(!['move','brief','schedule'].includes(o.intent)&&!opts.eventId)o.eventId=undefined
  if(!o.account&&o.intent!=='connect'&&o.intent!=='summary'&&o.intent!=='routine'){
   if(o.mailId)o.account=s.inbox.find(m=>m.id===o.mailId)?.account
   if(o.eventId)o.account=s.events.find(e=>e.id===o.eventId)?.account
  }
  if(area){
   o.area=area
   if(!o.account&&area.account!=='all')o.account=area.account
   if(!o.source&&area.source!=='all')o.source=area.source
   if(area.page==='inbox'&&o.intent==='summary')o.wantsMail=true
   if(area.page==='meetings'&&o.intent==='summary'&&!o.wantsMail)o.intent='agenda'
  }
  if(o.intent==='reply'&&!o.mailId&&area?.page!=='meetings'){
   const report=areaReport(s,area||areaContext(s,device,'inbox'),o.account,o.source)
   const choices=replyChoices(text,report.messages)
   if(choices?.length===1&&!report.notices.length&&validThread(s,device,threadRef(s,'inbox',choices[0].id)))o.mailId=choices[0].id
  }
  if(o.intent==='brief'&&!o.eventId&&area?.page!=='inbox'&&(!area||area.account==='all'||!o.account||o.account===area.account)){
   const calendars=areaReport(s,area||areaContext(s,device,'meetings'),o.account)
   const next=nextBrief(text,appointments(s),s.recaps,calendars)
   if(next&&(phone||briefStatus(s,device,next.id).allowed&&validThread(s,device,threadRef(s,'meetings',next.id))))o.eventId=next.id
  }
  const ref=o.mailId?threadRef(s,'inbox',o.mailId):o.eventId?threadRef(s,'meetings',o.eventId):null
  if(phone&&o.intent==='brief'&&o.eventId){
   go('meetings',o.eventId)
   return
  }
  if(ref&&['reply','revise','brief','thread','move','schedule'].includes(o.intent)){
   setSourceRef(ref)
   const {area:parent,taskTab,agentId,taskId,...turn}=o
   change(d=>postThread(d,device,ref,{...turn,account:ref.account}))
   return
  }
  change(d=>postToGeni(d,device,host,o,Date.now(),key))
 }
 useEffect(()=>{
  if(!request)return
  if(request.stage){
   if(enabled&&!scoped&&!meeting){
    if(draft.trim()&&draft!==request.text)setReview({key,stage:request.text})
    else setDraft(request.text)
   }
  }else if(enabled)append(request.text,request)
  setRequest(null)
 },[request?.id])
 useEffect(()=>{if(geni&&scroll.current){const elem=scroll.current;const current=elem.querySelector('.current-turn');elem.scrollTop=current?current.offsetTop-12:0}},[geni,last?.id,meeting,key])
 // Focus during the panel transition, before a user can start typing elsewhere.
 useLayoutEffect(()=>{if(!hidden&&geni&&!narrow&&!meeting)textRef.current?.focus({preventScroll:true})},[geni,meeting,hidden,taskManager])
 const suggestions=taskArea&&v.taskTab==='suggested'?[
   ...(selected?[['Why this suggestion?','geniSpark','taskExplain']]:[]),['Review my suggestions','inbox','taskReview'],['Show all tasks','tasks']]:
  taskArea?[['What runs next?','clock','taskUpcoming'],...(selected?[['Explain this schedule','geniSpark','taskExplain']]:[]),['Review my schedules','history','taskReview']]:
  inTasks?[['What needs me?','geniSpark','taskReview'],...(!filteredTasks?[['Work through my to-dos','tasks']]:[]),['Show suggested tasks','inbox'],['Show scheduled tasks','clock']]:
  fresh&&!scoped?[['Connect my inbox and calendar','plug','connect'],['Show me active tasks','tasks','work'],['Open a terminal','terminal','terminal']]:
  area?.page==='inbox'?[['What needs a reply?','inbox','summary'],['Draft a reply','reply','reply'],['Check inbox sources','plug','areaSources']]:
  area?.page==='meetings'?[['Plan my day','calendar2','agenda'],['Find 30 free minutes','clock','free'],['Prepare for a meeting','geniSpark','brief']]:
  page==='devices'?[...computers(s).slice(0,3).map(id=>['What depends on '+s.devices[id].name+'?',s.devices[id].icon,'impact']),['Check my agents','terminal','work']]:
  !useLocal?[['What needs my attention?','inbox','summary'],['Prepare my next meeting','calendar2','brief'],...(device==='desk'?[['New team','team','team']]:[])]:
  page==='inbox'&&item?.id==='ship'?[['Can we ship on Friday?','bolt','release'],['Draft a reply','reply','reply'],['Summarize this email','mail','thread']]:
  page==='inbox'&&item?[['Summarize this '+(item.channel?'thread':'email'),kindOf(item),'thread'],['Draft a reply','reply','reply'],item.channel?['Create a task','tasks','newTask']:['Find a meeting time','calendar2','schedule']]:
  page==='meetings'?[['Prepare me for this meeting','geniSpark','brief'],['Find a new time','clock','move'],['What should I ask?','calendar2','brief']]:
  [['Explain the latest output','terminal','explain'],['Show agent activity','usage','work'],['Open linked task','tasks','linked']]
 function send(){
  if(!enabled||!draft.trim())return
  const skill=!scoped&&!meeting&&expandSkill(draft,prefs.skills)
  if(skill?.missing){setDraft(skill.missing+' ');textRef.current?.focus();return}
  setDraft('')
  append(skill?.text||draft.trim(),{},draft)
 }
 return <aside className={'geni'+(inTasks?' tasks-geni':'')} aria-label="Ask Geni" hidden={hidden}>
  <header className={'row'+(taskManager?' task-manager-head':'')}><Orb s={28}/><h2 className="grow ellipsis">{taskManager?'Manage Tasks':'Ask '+(enabled&&prefs.name||'Geni')}</h2>
   <Btn icon="history" className="browse-geni" label="Conversation history" onClick={()=>browseGeni({section:meeting?'live':sourceRef?.page||area?.page||'all'})}><span>History</span></Btn>
   <Btn icon="settings" label="Geni settings" onClick={()=>show('settings',{tab:'geni',host})}/>
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)} size={19}/></header>
  {phone?scoped?null:<div className="geni-computer row">
   <Choice label="Geni computer" icon={s.devices[host].icon} value={host} options={computers(s).map(id=>[id,s.devices[id].name])} set={switchHost}/>
   <span className="grow"/><Dot color={enabled?'teal':'grey'}/><small>{enabled?'Connected':access==='offline'?'Offline':'Access off'}</small>
  </div>:!taskManager&&(meeting||active)&&<div className={'geni-modes'+(active?' in-call':'')}>
   <Seg label="Assistant view" className="fill" value={geniMode} set={setGeniMode} options={[['normal','Normal','geniSpark'],['meeting','Live meeting','mic']]}/>
  </div>}
  {decision?.target?<section className="live-body scroller" aria-label="Switch Geni computer">
   <h3>Switch to {s.devices[decision.target].name}?</h3>
   <p>Your unsent question belongs to {s.devices[host].name}. It will stay here unless you discard it.</p>
   <div className="row wrap"><Btn kind="outline" autoFocus onClick={()=>setReview(null)}>Keep my draft</Btn>
    <Btn kind="danger" onClick={()=>switchHost(decision.target,true)}>Discard draft and switch</Btn></div>
  </section>:!enabled&&!meeting?<div className="live-body"><h3>{s.devices[host].name}</h3><p>{scoped?'This connection changed. Reopen the conversation from its source.':access==='missing'?'The selected CLI is unavailable. Choose a profile in Geni settings.':access==='offline'?'Reconnect this computer to continue the same conversation.':access==='denied'?'Allow Geni access for this phone on the managing computer.':'Geni is turned off on this computer.'}</p>
   {phone&&!scoped&&access==='offline'&&<div className="g-input"><textarea aria-label="Message Geni" rows={3} value={draft} placeholder={'Draft for '+s.devices[host].name+'…'} onChange={e=>setDraft(e.target.value)}/><small>Draft only. Review and send after reconnecting.</small></div>}
   {scoped?<Btn kind="soft" onClick={backFromItem}>{backLabel}</Btn>:<Btn kind="soft" onClick={()=>show('settings',{tab:['disabled','missing'].includes(access)?'geni':'devices',host})}>{['disabled','missing'].includes(access)?'Geni settings':'Device access'}</Btn>}</div>:
   meeting?<LiveMeeting/>:decision?.stage?<section className="live-body scroller" aria-label="Review a new draft">
    <h3>Replace your unsent draft?</h3>
    <p>{decision.stage}</p>
    <p>The new question will be editable before you send it.</p>
    <div className="row wrap"><Btn kind="outline" autoFocus onClick={()=>setReview(null)}>Keep my draft</Btn>
     <Btn kind="soft" onClick={()=>{setDraft(decision.stage);setReview(null)}}>Replace draft</Btn></div>
   </section>:decision?<section className="live-body scroller" aria-label="Clear normal Geni history">
    <h3>{!decision.history?'Nothing to clear':temporary?'Clear temporary chat?':'Clear saved conversation?'}</h3>
    {decision.history&&<p>{areaLabel||(taskLocation||'Main Geni')} · {temporary?'This removes the recent phone exchanges on '+s.devices[host].name+'.':'This clears this conversation on '+s.devices[host].name+' and devices sharing its history.'} Your drafts and other conversations stay in place.</p>}
    {decision.history!==conversationReview(s,device,Date.now(),scope)&&<p className="warning" role="alert">The conversation changed. Review it again before clearing.</p>}
    <div className="row wrap"><Btn kind="outline" autoFocus onClick={()=>setReview(null)}>{decision.history?'Cancel':'Done'}</Btn>
     {!!decision.history&&<Btn kind="danger" disabled={decision.history!==conversationReview(s,device,Date.now(),scope)} onClick={confirmClear}>{temporary?'Clear temporary chat':'Clear saved chat'}</Btn>}</div>
   </section>:first?<LaunchPlan/>:<>
  {scoped?<div className="thread-context">
   <div className="row"><I n={iconFor(sourceRef.kind)} s={15}/><b className="grow ellipsis" title={sourceRef.title}>{sourceRef.title}</b>
    {sourceRef.key!==context?.key&&<Btn icon="arrowNE" label={sourceRef.kind==='cal'?'Open event':'Open message'} onClick={()=>go(sourceRef.page,sourceRef.id)}/>}
    <Btn kind="quiet" label={stored?.pinned?'Unpin conversation':'Pin conversation'} icon="pin" aria-pressed={!!stored?.pinned} onClick={flipPin}/></div>
   <div className="row"><small className="grow">{accounts[sourceRef.account].name} · {sourceRef.kind==='cal'?'Meeting prep':'This thread only'}</small>
    <button onClick={backFromItem}><I n="back" s={14}/>{backLabel}</button></div>
  </div>:area?<div className="row area-context">
    <I n={areaPage==='inbox'?'inbox':'calendar2'} s={16}/>
    <button className="grow account-picker" aria-label={'Choose '+areaName+' agent'} title="Talk to an account agent" onClick={()=>showAccount(areaPage,null,{manage:!!areaOverride})}>
     <b className="ellipsis">{areaLabel}</b><I n="chevron" s={14}/>
    </button>
    {areaOverride?<button onClick={()=>setAreaOverride(null)}>Back to view</button>:context&&<button onClick={()=>setSourceRef(context)}>{context.kind==='cal'?'This event':'This thread'}<I n="arrowNE" s={13}/></button>}
    {thread.length>0&&<Btn kind="quiet" icon="trash" label="Clear conversation" onClick={reviewClear}/>}
  </div>:null}
  {phone&&!scoped&&<div className="phone-history"><I n={temporary?'clock':'history'} s={14}/><span>{temporary?'Temporary chat · Last 6 exchanges. Clears after 20 minutes without a new reply.':'Saved history shared with '+s.devices[host].name+'.'}</span></div>}
  {chatTab&&<div className="geni-context row"><I n={chatTab==='all'?'tasks':chatTab==='suggested'?'geniSpark':'clock'} s={14}/><span className="grow ellipsis">{[taskLocation,taskManager?filterName:selected?.title,v.taskQuery&&'“'+v.taskQuery+'”'].filter(Boolean).join(' · ')}</span>
    {taskManager&&<button className="context-toggle" onClick={()=>setGeni(true)}>Back to Ask Geni</button>}
  </div>}
  {onPhoneTask&&<div className="geni-context row"><I n="lock" s={14}/><span>Private checklist excluded. Use Send to computer to share a copy.</span></div>}
  {!scoped&&!!local&&<div className="geni-context row"><I n={useLocal?'link':'globe'} s={14}/><span className="ellipsis">{useLocal?local:'My workspace'}</span><span className="grow"/><button className="context-toggle" onClick={()=>{setGlobal(!global)}}>{global?'Use current view':'Remove context'}</button></div>}
  <div className="grow scroller g-chat" ref={scroll}>
   {stored?.events.length>0&&<div className="thread-trail">{stored.events.slice(-3).map((item,i)=><small key={i}><I n="checkCircle" s={13}/>{item.label}</small>)}</div>}
   {!thread.length?<div className="g-welcome">
    {taskManager&&taskList?<TaskWelcome view={taskList}/>:<><h2>{inTasks?v.taskTab==='suggested'?'What’s worth adding?':taskArea?'What should run next?':'What needs attention?':fresh?'What can I set up?':area?.page==='inbox'?'What needs attention?':area?'How does your day look?':useLocal?'How can I help here?':'How can I help?'}</h2>
    <p>{taskArea?v.taskTab==='suggested'?'I can explain each idea and show where it came from.':'Describe a task and a time, or check what’s scheduled.':scoped?sourceRef.kind==='cal'?'This chat stays with the event. Live audio and private questions stay separate.':'This conversation stays with the original thread.':fresh?'Ask about your work or connect an account.':area?area.agents.length?(areaPage==='inbox'?'I can find what needs a reply and draft it for you.':'I can find time or prepare your next meeting.'):'Connect an account to get started.':useLocal?'Ask about the selected session or remove its context.':'Tell me what you need. Add a time to schedule it.'}</p></>}
    {prefs.suggestions&&suggestions.map(([title,icon,intent])=><button key={title} className="g-option" onClick={()=>intent==='team'?show('roomSetup'):append(title,{intent})}><I n={icon} s={17}/>{title}<span className="grow"/><I n="arrowNE" s={14}/></button>)}
    {!scoped&&!area&&!inTasks&&!fresh&&!useLocal&&prefs.suggestions&&<div className="extra-prompts"><button onClick={()=>append('Set up a morning briefing',{intent:'routine'})}><I n="sun" s={16}/>Set up a morning briefing</button></div>}
   </div>:<>{thread.map((entry,index)=><div key={entry.id} className={'g-turn '+(index===thread.length-1?'current-turn':'')}>
    <div className="ask-bubble">{entry.text}</div>
    {index===thread.length-1?<div className="answer" aria-live="polite"><div className="row bygeni"><Orb s={20}/>{prefs.name||'Geni'}</div>{entry.intent==='automatic'?<AutomaticReply result={entry.receipt}/>:<Answer entry={entry} append={append}/>}</div>:
    entry.intent==='automatic'?<AutomaticReply result={entry.receipt} earlier/>:
    <button className="revisit" onClick={()=>append(entry.text,{...entry,id:uid()})}><I n="history" s={14}/>Show current result</button>}
   </div>)}</>}
  </div>
  <div className="g-compose">{!scoped&&!area&&<NoticeLinks/>}<div className="g-input"><textarea ref={textRef} rows={2} aria-label="Message Geni" value={draft} placeholder={taskManager&&!taskArea?'Ask about your tasks…':taskArea?v.taskTab==='suggested'?'Ask about suggestions…':'What should I do and when?':scoped?sourceRef.kind==='cal'?'Ask about this meeting…':'Ask about this thread…':area?'Ask about your '+(area.page==='inbox'?'inbox':'calendar')+'…':phone?'Ask on '+s.devices[host].name+'…':'Ask '+(prefs.name||'Geni')+' anything…'} onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();send()}}}/><div className="row">{scoped?<small>Only in this conversation</small>:area?<Btn icon="clock" kind="quiet" label="Check sources" onClick={()=>show('checkStatus',{kind:areaPage==='inbox'?'inbox':'calendar',account:area.account})}>Sources</Btn>:<Btn icon="plug" kind="quiet" label="Review connected tools" onClick={()=>append('Which tools are connected to Inbox and Calendar?',{intent:'routes'})}>Tools</Btn>}
    {!phone&&!scoped&&!taskManager&&!active&&<Btn icon="mic" kind="quiet" label="Live meeting" onClick={()=>setGeniMode('meeting')}>Live meeting</Btn>}
    <span className="grow"/>
    {!area&&!scoped&&thread.length>0&&<Btn kind="quiet" icon="trash" label="Clear conversation" onClick={reviewClear}/>}
    <Btn label="Send to Geni" icon="arrowUp" kind="send" disabled={!draft.trim()} onClick={send}/></div></div><small>Preview · Sample responses and actions</small></div>
 </>}
 </aside>
}
function AutomaticReply({result,earlier}){
 const {s,device,go,change}=useDesk()
 const {host,request,jobId,error,stopped}=result
 if(error)return <p role="status">{error}</p>
 if(stopped)return <p>I won’t start another task. The current one can finish.</p>
 if(jobId){
  const job=s.routines.find(r=>r.id===jobId&&jobVisible(s,device,r))
  if(!job)return <p>This schedule is no longer available here.</p>
  return <><p><b>{job.title}</b><br/>{job.next&&!job.active?'Paused · ':''}{scheduleTiming(job)} · {s.devices[host].name}</p>
   <Btn kind="soft" onClick={()=>go('tasks',null,{taskTab:'scheduled',routineId:jobId,detail:true,host:'all'})}>View schedule</Btn></>
 }
 const state=s.taskChecks?.[host],record=state?.automatic
 if(!record||record.id!==request||device==='phone'&&checksAccess(s,device,host))return <p>See Tasks for the latest progress.</p>
 const task=s.tasks.find(t=>t.id===record.last&&visible(s,device,t.host))
 if(!task)return <p>This task is no longer available.</p>
 const more=!!state.queue,working=task.status==='working'
 return <>
  <p>{record.error?'I stopped before starting another task. '+record.error:
   record.stopped?'I won’t start another task.':
   working?'I’m working on “'+task.title+'”.'+(more?' I’ll continue with the remaining '+accounts[record.account].name+' tasks as each one finishes.':''):
   task.status==='ready'||task.status==='done'?record.started===1?'The result is ready to review.':record.started+' tasks are ready to review.':'This task needs your attention.'}</p>
  {!!record.extra&&<p>I can handle 12 at a time. The other tasks will stay on your list.</p>}
  {!earlier&&<div className="row wrap"><Btn kind="soft" onClick={()=>go('tasks',task.id)}>Open task</Btn>
   {more&&<Btn kind="text" onClick={()=>change(d=>stopWork(d,device,host,request))}>Stop after this task</Btn>}</div>}
 </>
}
function AccountCoverage({report,details=false}){
 const current=report.agents.filter(a=>a.inputs.some(i=>report.allows(a.account,i.kind)))
 return <div className="area-inputs">
  {details?report.agents.map(a=><div key={a.account}><strong>{accounts[a.account].name}</strong> · {a.inputs.map(i=>roles[i.kind]+(i.summaryOnly?' (summaries)':'')).join(', ')}</div>):
   !!current.length&&<span>{current.map(a=>accounts[a.account].name).join(' + ')} · {report.notices.length?'Partial results':'Connected sources'}</span>}
  {report.notices.map(n=><SourceNotice answer key={n.account+n.kind} {...n}/>)}
 </div>
}
function TaskWelcome({view}){
 const {s}=useDesk()
 const {tab,rows}=view
 const total=(n,label)=>n+' '+label+(n===1?'':'s')
 if(tab==='suggested')return <><h2>{rows.length?total(rows.length,'suggestion'):'No suggestions to review'}</h2>
  <p>{rows.length?'I can explain each idea and show where it came from.':'Follow-ups from messages and meetings appear here.'}</p></>
 if(tab==='scheduled'){
  const active=rows.filter(r=>scheduleState(s,r)==='Active')
  return <><h2>{active.length?total(active.length,'active schedule'):'No upcoming runs'}</h2>
   <p>{active.length?'Up next · '+active[0].title:'Tell me what to do and when to run it.'}</p></>
 }
 const open=rows.filter(t=>t.host!=='phone'&&t.status!=='done')
 const waiting=open.filter(t=>taskStatus(s,t)==='waiting').length
 const ready=open.filter(t=>taskStatus(s,t)==='ready').length
 return <><h2>{open.length?total(open.length,'open task'):'No open computer tasks'}</h2>
  <p>{[waiting&&(waiting===1?'1 needs input':waiting+' need input'),ready&&ready+' ready for review'].filter(Boolean).join(' · ')||'I can help you plan and delegate work.'}</p></>
}
function TaskAnswer({entry}){
 const {s,device,go,v}=useDesk()
 const tab=entry.taskTab||'all'
 const inView=v.page==='tasks'&&v.taskTab===tab
 const view=taskView(s,device,inView?v:{taskTab:tab})
 const all=tab==='all',suggested=tab==='suggested'
 const open=id=>go('tasks',all?id:null,{taskTab:tab,[view.field]:id,detail:true,host:inView?v.host:'all',taskQuery:inView?v.taskQuery:''})
 if(entry.intent==='taskGuard')return <>
  <p>{all?'Nothing started. Choose a computer task or clear the filters before delegating. Private phone tasks stay on your phone.':suggested?'Add a suggestion to All before asking me to work on it.':'Choose a task in All to start work. Your schedules are unchanged.'}</p>
  <Btn kind="soft" onClick={()=>go('tasks',null,{taskTab:'all',host:'all',taskQuery:'',detail:false})}>Show all tasks</Btn>
 </>
 const one=entry.intent==='taskExplain'
 const items=view.rows.filter(row=>{
  if(one)return row.id===entry.itemId
  if(all)return row.host!=='phone'&&row.status!=='done'
  if(entry.intent==='taskUpcoming')return scheduleState(s,row)==='Active'
  return true
 })
 const priority=['waiting','ready','paused','offline','todo','working']
 if(all)items.sort((a,b)=>priority.indexOf(taskStatus(s,a))-priority.indexOf(taskStatus(s,b)))
 if(!items.length)return <p>{one?'That item is no longer in this view.':all?'No open computer tasks in this view.':entry.intent==='taskUpcoming'?'No active schedules in this view.':view.empty+'.'}</p>
 const summary=all?'Tasks that need input or review come first.':suggested?'Add the ones you want to do. I’ll wait for you to start them.':
  entry.intent==='taskUpcoming'?'Upcoming runs, earliest first.':'You can review timing and results in each schedule.'
 return <>
  {!one&&<p>{summary}</p>}
  {items.map(row=>{
   const state=!all&&!suggested&&scheduleState(s,row)
   const detail=all?accounts[row.account].name+' · '+s.devices[row.host].name:suggested?row.reason:
    [state,state!=='Completed'&&scheduleTiming(row),row.history?.[0]?.state&&'Last run · '+row.history[0].state].filter(Boolean).join(' · ')
   return <button key={row.id} className="g-result" onClick={()=>open(row.id)}>
    {all?<Status value={taskStatus(s,row)} iconOnly/>:<I n={suggested?'geniSpark':'clock'}/>}
    <span className="grow"><b>{row.title}</b><small>{detail}</small></span><I n="right" s={14}/>
   </button>
  })}
  {one&&suggested&&<p>Source · {items[0].origin}{items[0].when&&' · '+items[0].when}</p>}
  {one&&!suggested&&<p>{items[0].history?.[0]?.summary||'Open this schedule to review its settings.'}</p>}
 </>
}
function Answer({entry:q,append}){
 const {s,device,go,show,navigate,notify,change,v,setGeni,ask,areaOverride}=useDesk()
 const {intent,account}=q
 if(['taskReview','taskExplain','taskUpcoming','taskGuard'].includes(intent))return <TaskAnswer entry={q}/>
 const inbox=q.area?.page==='inbox',calendar=q.area?.page==='meetings'
 const report=q.area&&areaReport(s,q.area,account,q.source)
 if(q.area&&(q.area.account!=='all'&&account&&q.area.account!==account||q.area.source!=='all'&&q.source&&q.area.source!==q.source)){
  return <><p>That request is outside the selected filter.</p><Btn kind="soft" onClick={()=>ask(null,{areaPage:q.area.page})}>Ask across all accounts</Btn></>
 }
 if(intent==='areaSources'&&report)return <><h3>Inbox sources</h3><AccountCoverage report={report} details/>
  <Btn kind="soft" icon="clock" onClick={()=>show('checkStatus',{kind:'inbox',account:q.area.account})}>Check status</Btn></>
 if(inbox&&['agenda','brief','move','free'].includes(intent)||calendar&&['summary','thread','reply','revise'].includes(intent)){
  const target=inbox?'meetings':'inbox'
  return <><p>Continue in {areaNames[target]} to use its accounts and history.</p>
   <Btn kind="soft" onClick={()=>ask(q.text,{areaPage:target,intent,account,source:q.source,hint:q.hint})}>Ask about {areaNames[target]}</Btn></>
 }
 const mails=inbox?report.messages:s.inbox.filter(m=>(!account||m.account===account)&&(!q.source||kindOf(m)===q.source))
 const m=q.mailId?mails.find(m=>m.id===q.mailId):mails.find(m=>m.priority&&!s.handled[m.id]&&!s.snoozed[m.id])||mails[0]
 const cal=appointments(s).filter(e=>calendar?report.allows(e.account,'cal'):!account||e.account===account)
 const hint=q.hint||{}
 const day=hint.day??0
 const event=q.eventId?cal.find(e=>e.id===q.eventId):cal.find(e=>e.day===day)||cal[0]
 const tasks=s.tasks.filter(t=>t.host!=='phone'&&visible(s,device,t.host)&&t.status!=='done')
 const task=s.tasks.find(t=>t.id===q.taskId&&t.host!=='phone'&&visible(s,device,t.host))
 const session=s.sessions.find(x=>(x.id===(q.agentId||task?.agent))&&sessionVisible(s,device,x))
 const choose=(feature,resume=intent,a=account)=><Connection entry={{...q,feature,resume,account:a}} append={append}/>
 if(intent==='impact'){
  const id=computers(s).sort((a,b)=>s.devices[b].name.length-s.devices[a].name.length).find(k=>q.text.toLowerCase().includes(s.devices[k].name.toLowerCase()))||'pc'
  const {sessions,feeds,routines}=dependencies(s,id,device)
  return <><h3>{s.devices[id].name} · {s.live[id]?'Online':'Offline'}</h3>
   <p>While this computer is offline, remote input and these checks are unavailable. Your other computers can keep working.</p>
   {feeds.map(f=><button key={f.label} className="g-result" onClick={()=>show('agentRoute',f)}><I n={iconFor(f.kind)}/><span className="grow">{f.label}</span><I n="right"/></button>)}
   {routines.filter(r=>device==='desk'||!r.host||s.grants[r.host]?.schedule).map(r=><small key={r.id}>{r.title} · {r.when} at {r.at}</small>)}
   <p>{sessions.length} shared sessions</p>
   <Btn kind="soft" icon="both" onClick={()=>go('devices',id)}>View device</Btn></>
 }
 if(intent==='goal'){
  const text=q.text==='Plan the Friday release'?releasePrompt:q.text.replace(/^\/goal\s*/i,'')
  const linked=isReleaseRequest(text)&&account!=='personal'
  const check=linked&&releaseState(s,device)
  const active=linked&&releaseGoal(s)
  if(linked&&(!check||!s.access.work.mail||!mails.some(row=>row.id==='ship'&&!row.summaryOnly)))return <p>Open the Work inbox and share the release task before linking this goal.</p>
  if(active||check?.complete||check?.watching)return <><p>{check.complete?'The release checks are complete.':'Geni is already following the release.'}</p>
   <Btn kind="soft" onClick={()=>show('goalDetails',{release:true})}>View plan</Btn></>
  const existing=s.goals.find(g=>goalVisible(s,g,device)&&g.title===text&&!['done','stopped'].includes(g.phase))
  if(existing)return <Btn kind="soft" onClick={()=>show('goalDetails',{id:existing.id})}>View plan</Btn>
  return <><h3>Work with a team</h3>
   <p>{linked?'Implement the fix, get an independent review, then check staging and draft Maya’s reply.':'Check the agents and their roles before sending your request.'}</p>
   <Btn kind="primary" icon="hash" onClick={()=>show('roomSetup',{...teamWork(text,linked),account})}>Review team</Btn></>
 }
 if(intent==='release'){
  const check=releaseState(s,device)
  const msg=mails.find(m=>m.id==='ship'&&!m.summaryOnly)
  if(!check||account==='personal')return <p>No shared release session is available for this request.</p>
  return <><h3>{check.summary}</h3><Host id={check.session.host}/>
   <p>{!check.online?s.devices[check.task.host].name+' is offline. Last result at '+check.checkedAt+'.':check.fixing?'A repair is in progress. Wait for staging before confirming Friday.':check.failed?'The New York CSV export failed on staging. Hold off on confirming Friday.':check.complete?'The CSV export passed. Confirm the release date with the team before promising it.':check.ready?'One export check is still running. Wait for its result before confirming Friday.':'The last check is paused.'}</p>
   {check.online&&check.failed&&!check.fixing?<Btn kind="primary" onClick={()=>show('roomSetup',{verified:true,release:true})}>Plan a fix</Btn>:<Btn kind="text" onClick={()=>show('goalDetails',{release:true})}>View plan</Btn>}
   <Btn kind="outline" icon="terminal" onClick={()=>go('agents',check.session.id,{terminalOnly:true})}>View checks</Btn>
   {msg&&!answered(s)&&<>
    {check.online&&check.ready&&check.available&&!check.complete&&(check.watching?<p>I’m waiting for the last check. Nothing will be sent.</p>:<Btn kind="soft" onClick={()=>change(d=>watchRelease(d,device))}>Watch checks</Btn>)}
    <Btn kind="text" icon="mail" onClick={()=>go('inbox',msg.id)}>Open Maya’s email</Btn>
   </>}</>
 }
 if(intent==='routes'&&device==='phone')return <AgentSummary account={account}/>
 if(intent==='routes')return <>
  <h3>Connected tools</h3>
  <p>One agent can handle email, Slack, Jira and calendar through its MCP tools. Choose which tools it uses for each account.</p>
  <AgentSummary account={account}/>
  <Btn kind="soft" icon="plug" onClick={()=>append('Find agents for my inbox and calendar',{intent:'connect',account,feature:'both'})}>Use one agent</Btn>
  <Btn kind="text" onClick={()=>show('settings',{tab:'accounts'})}>Manage</Btn></>
 if(intent==='connect')return <Connection entry={{...q,feature:q.feature||'both',resume:q.resume||'summary'}} append={append}/>
 if(intent==='routine')return <RoutinePlan entry={q} append={append}/>
 if(intent==='summary'||intent==='agenda'){
  const priority=mails.filter(m=>mailGroup(s,m,device)==='Your turn')
  const queue=attention(s,device).filter(x=>x.task&&x.task.host!=='phone'&&(!account||x.task.account===account))
  const agenda=cal.filter(e=>e.day===day)
  const hasMail=Object.keys(s.access).some(id=>(!account||id===account)&&inboxKinds.some(k=>(!q.source||k===q.source)&&s.access[id][k]))
  const hasCal=Object.keys(s.access).some(id=>(!account||id===account)&&s.access[id].cal)
  if(report&&report.agents.length&&(calendar?!hasCal:!hasMail))return <AccountCoverage report={report}/>
  if(intent==='agenda'&&!hasCal)return choose('cal')
  if(intent==='summary'&&q.source&&!hasMail&&account==='personal'&&q.source!=='mail')return <p>{roles[q.source]} isn’t available for Personal. Try your Work account.</p>
  if(intent==='summary'&&q.wantsMail&&!hasMail)return choose(q.source||'both')
  if(intent==='summary'&&!hasMail&&!hasCal&&!queue.length){
   if(account||report||Object.values(s.bindings).some(row=>Object.values(row).some(Boolean)))return choose('both')
   return <><p>No task needs your input right now.</p>
    <Btn kind="text" icon="plug" onClick={()=>append('Connect Inbox and Calendar',{intent:'connect',feature:'both'})}>Connect Inbox and Calendar</Btn></>
  }
  return <>
   {q.connected&&<div className="success-text"><I n="checkCircle" s={15}/>{accounts[account]?.name} tools ready</div>}
   {report&&<AccountCoverage report={report}/>}
   <h3>{inbox?'Inbox priorities':(account?accounts[account].name+' · ':'')+niceDate(day,true)}</h3>
   {intent==='summary'&&!q.wantsMail&&queue.length>0&&<><p>Agent questions and reviews</p>{queue.map(({task:t})=><button className="g-result" key={t.id} onClick={()=>go('tasks',t.id)}><Status value={t.status} iconOnly/><span className="grow">{t.title}<small>{s.devices[t.host].name}</small></span><I n="right"/></button>)}</>}
   {intent==='summary'&&hasMail&&<><p>{priority.length?(priority.length===1?'One message needs a reply.':priority.length+' messages need a reply.'):report?.notices.length?'No priority messages in the available results.':'You’re caught up on priority messages.'}</p>
   {priority.map(msg=><button className="g-result" key={msg.id} onClick={()=>go('inbox',msg.id,inbox?{scope:q.area.account,source:q.area.source}:{})}><Avatar who={msg.who} size={29}/><div className="grow"><b>{msg.subject}</b><small>{people[msg.who].name} · {msg.channel||roles[kindOf(msg)]} · {accounts[msg.account].name}</small></div><I n="right" s={14}/></button>)}</>}
   {!inbox&&hasCal&&!q.source&&<><p>{agenda.length?'On your calendar':report?.notices.length?'No events in the available results.':'No events on your connected calendars for this day.'}</p>
    {(intent==='agenda'?agenda:agenda.slice(0,2)).map(e=><button className="g-result" key={e.id} onClick={()=>go('meetings',e.id)}><span className="g-time">{time(e.at)}</span><span className="grow">{e.title}<small>{accounts[e.account].name}</small></span><I n="right" s={14}/></button>)}</>}
   {inbox&&m?<Btn kind="soft" icon="reply" onClick={()=>append('Draft a reply',{intent:'reply',account,source:q.source})}>Draft a reply</Btn>:calendar&&agenda.length?<Btn kind="soft" icon="geniSpark" onClick={()=>append('Prepare for a meeting',{intent:'brief',account,hint:{day}})}>Prepare for a meeting</Btn>:null}
   {!report&&<>
    {intent==='summary'&&m&&<Btn kind="soft" onClick={()=>go('inbox',(priority[0]||m).id)}>Open inbox<I n="arrowRight" s={14}/></Btn>}
    <Btn kind="text" icon="plug" onClick={()=>show('settings',{tab:'accounts'})}>Connected tools</Btn>
    {device==='desk'&&!q.source&&(!hasMail||!hasCal)&&<Btn kind="text" onClick={()=>append('Connect my '+(!hasMail?'inbox':'calendar'),{account,intent:'connect',feature:!hasMail?'mail':'cal',resume:'summary'})}>Connect {hasMail?'calendar':'inbox'}</Btn>}
    {!q.source&&hasMail&&hasCal&&<button className="subaction" onClick={()=>append('Send me a weekday brief',{intent:'routine',account})}>Make this a morning brief <I n="arrowRight" s={14}/></button>}
   </>}
  </>
 }
 if(['schedule','move','free'].includes(intent)){
  const source=q.mailId?m:undefined
  if(calendar&&intent==='free'&&report.notices.length)return <><AccountCoverage report={report}/><p>I can’t confirm a free time across these calendars. Check the missing sources or choose one connected account.</p></>
  const target=account||source?.account||(q.eventId&&event?.account)||Object.keys(s.access).find(id=>s.access[id].cal)
  if(!q.mailId&&!account&&!q.eventId&&intent==='schedule'&&Object.keys(s.bindings).some(id=>s.bindings[id].cal&&!s.access[id].cal))return choose('cal')
  if(!target||!s.access[target].cal)return choose('cal',intent,target)
  const duration=hint.duration||30
  const on=hint.day??(intent==='free'?0:1)
  const guests=hint.guests?.length?hint.guests:source?.guests|| (source?[source.who]:[])
  if(guests.some(k=>target==='personal'?k!=='avery':k==='avery'))return <p>Some guests aren’t in your {accounts[target].name} account. Choose guests from one account before scheduling.</p>
  const options=times(s,on,duration,null,guests).filter(t=>!t.reason&&(on>0||on===0&&t.at>=555))
  const at=hint.at??options.find(t=>t.at>=840)?.at??options[0]?.at??840
  const reason=conflict(s,on,at,duration,null,guests)
  const draft={...scheduleDefaults(source),account:target,title:hint.title||source?.subject||'New meeting',guests,day:on,at,duration}
  if(intent==='free')return <>
   <h3>{niceDate(on,true)} · Berlin</h3>{calendar?<AccountCoverage report={report}/>:<Badge id={target}/>}
   {hint.at!=null&&<p>{range(at,duration)} · {reason||'Free on available calendars'}</p>}
   {!calendar&&Object.keys(s.bindings).filter(id=>s.bindings[id].cal&&!s.access[id].cal).map(id=><p key={id} className="warning">{accounts[id].name} availability is missing. Check its connection.</p>)}
   <p>{options.length?'Available for '+duration+' minutes':'No open slots during meeting hours.'}</p>
   {options.filter(t=>hint.at==null||t.at>=at).concat(options.filter(t=>hint.at!=null&&t.at<at)).slice(0,3).map(t=><button className="g-result" key={t.at} onClick={()=>show('invite',{event:{...draft,at:t.at}})}><I n="calendar2"/><span className="grow">{range(t.at,duration)}</span>Schedule here</button>)}
  </>
  if(intent==='move'){
   if(!event||!q.eventId)return <><p>Pick the meeting to move.</p>{cal.slice(0,6).map(e=><button className="g-result" key={e.id} onClick={()=>show('invite',{event:e,more:true})}><I n="calendar2"/><span className="grow">{e.title}<small>{niceDate(e.day)} · {time(e.at)}</small></span><I n="right"/></button>)}</>
   return <><p>Choose another time for <b>{event.title}</b>. I’ll check your calendars before you update guests.</p><Btn kind="soft" onClick={()=>show('invite',{event:{...event,at:hint.at??event.at,day:hint.day??event.day},more:true})}>Change time</Btn></>
  }
  if(source?.id==='launch'&&hint.at==null&&on===1&&duration===30&&!hint.title)return <><Badge id={source.account}/><p>Maya asked for 30 minutes with you and Leo. Here are times from your connected calendars.</p><TimeSuggestions m={source} compact/></>
  return <><h3>{draft.title}</h3><p>{niceDate(on,true)} · {range(at,duration)} · Berlin</p><p>{accounts[target].name} calendar{guests.length?' · '+guests.map(k=>people[k].name).join(', '):''}</p>{!!reason&&<p className="warning">{reason}. Pick another time before confirming.</p>}<Btn kind="soft" icon="calendar2" onClick={()=>show('invite',{event:draft,more:!!reason})}>{reason?'View available times':'Review meeting'}</Btn></>
 }
 if(intent==='brief'){
  if(!event)return choose('cal')
  if(!q.eventId){
   const choices=hint.day==null?cal:cal.filter(e=>e.day===day)
   return <><p>{choices.length?'Which meeting should I prepare?':'No meetings on that day.'}</p>
    {(calendar?choices:choices.slice(0,6)).map(e=><button key={e.id} className="g-result" onClick={()=>{
     if(!calendar||device==='phone')go('meetings',e.id)
     if(device==='desk')ask(q.text,{eventId:e.id,account:e.account,intent:'brief',areaPage:areaOverride})
    }}><I n="calendar2"/><span className="grow">{e.title}<small>{niceDate(e.day)} · {time(e.at)} · {accounts[e.account].name}</small></span><I n="right"/></button>)}
    <Btn kind="text" onClick={()=>go('meetings')}>All meetings</Btn></>
  }
  if(device==='phone')return <PhoneBrief event={event}/>
  const brief=briefFor(s,event,device)
  return <><h3>{event.title}</h3><Badge id={event.account}/><p>{niceDate(event.day)} · {time(event.at)}</p><p>{brief.text}</p><b>Ask the team</b><p>{brief.ask}</p>
   <Btn kind="outline" icon="calendar2" onClick={()=>{if(!briefStatus(s,device,event.id).ready)change(d=>prepareBrief(d,device,event.id));go('meetings',event.id)}}>Open brief</Btn><Btn kind="text" icon="sliders" onClick={()=>show('sources',{event})}>Sources</Btn>{brief.mail&&<Btn kind="text" icon="link" onClick={()=>go('inbox',brief.mail.id)}>Source email</Btn>}</>
 }
 if(['thread','reply','revise','newTask'].includes(intent)){
  if(q.mailId&&m?.summaryOnly)return <p>This phone can read the summary. Ask the computer owner to share Inbox conversations before using the thread.</p>
  if(intent==='newTask')return <><p>Review the task before adding it.</p><Btn kind="soft" onClick={()=>show('newTask',{mailId:q.mailId})}>Make task</Btn></>
  if(!m)return choose(q.source||'mail')
  const choices=intent==='reply'?replyChoices(q.text,mails)||mails:mails
  if(!q.mailId)return <><p>{choices.length?'Which conversation should I use?':'I couldn’t find that person in the available conversations. Choose a message in Inbox.'}</p>
   {choices.length>1&&/\b(pass(?:ed)?|verified)\b/i.test(q.text)&&<p className="warning">“Passed” is unverified until a result matches the request.</p>}
   {choices.length>0&&choices.every(x=>x.summaryOnly)&&<p>Only summaries are shared. Allow Inbox conversations on the computer to reply.</p>}
   {choices.filter(x=>!x.summaryOnly).slice(0,inbox?choices.length:6).map(item=><button key={item.id} className="g-result" onClick={()=>{
    if(!inbox)go('inbox',item.id)
    ask(q.text,{intent,mailId:item.id,account:item.account,areaPage:areaOverride})
   }}><Avatar who={item.who} size={26}/><span className="grow">{item.subject}
     <small>{people[item.who].name} · {item.channel||roles[kindOf(item)]} · {accounts[item.account].name}</small></span><I n="right" s={15}/></button>)}
   <Btn kind="text" onClick={()=>go('inbox')}>All messages</Btn></>
  const modified=intent==='revise'
  const check=m.id==='ship'&&releaseState(s,device)
  const draft=m.channel?modified?'Thanks for the heads-up. '+(s.drafts[m.id]||m.draft).trim():m.draft:modified?'Hi '+people[m.who].name.split(' ')[0]+',\n\n'+(s.drafts[m.id]||m.draft).replace(/^Hi [^,]+,\s*/,'').replace(/\n+Alex[.!]?$/,'').trim()+'\n\nThanks,\nAlex':check?.online&&(check.ready||check.failed)?check.reply:m.draft
  return <><Badge id={m.account}/>{m.channel&&<small>{roles[m.kind]} · {m.channel}</small>}<p>{m.summary}</p>
   {check&&<button className="subaction" onClick={()=>go('agents',check.session.id,{terminalOnly:true})}>{check.online?check.summary:'Last known · '+check.summary}<I n="arrowNE"/></button>}
   {intent==='thread'?<Btn kind="soft" icon="reply" onClick={()=>append('Draft a reply',{intent:'reply',mailId:m.id,account:m.account})}>Draft a reply</Btn>:<>
   {['csv','bug-218'].includes(m.id)&&/\b(pass(?:ed)?|verified)\b/i.test(q.text)&&<p className="warning">Check the exact result. A local test cannot confirm Android or staging.</p>}
   <div className="g-quote">{draft}</div>
   <Btn kind="soft" onClick={()=>{const previous=s
    change(d=>setReplyDraft(d,m.id,draft,modified?undefined:check&&check.reply===draft?check.version:null))
    go('inbox',m.id)
    notify('Draft added',()=>change(d=>{if(d.drafts[m.id]===draft)restoreReplyDraft(d,m.id,previous)}))}}>{s.drafts[m.id]?'Replace my draft':'Use draft'}</Btn></>}
   {m.id==='launch'&&<Btn kind="text" onClick={()=>append('Find a time with Maya and Leo',{intent:'schedule',mailId:m.id,account:m.account})}>Find a time</Btn>}</>
 }
 if(intent==='updates'){
  const words=(q.filter||'').toLowerCase().split(/\s+/)
  const matches=s.sessions.filter(x=>sessionVisible(s,device,x)).filter(x=>{
   return words.every(w=>[x.title,x.project,x.tool,s.devices[x.host].name,sessionStatus(s,device,x)].join(' ').toLowerCase().includes(w))
  })
  return <><p>{matches.length?matches.length+' matching session'+(matches.length===1?'':'s'):'No matching sessions. Try a project, agent or computer name.'}</p>
   {matches.map(x=><button key={x.id} className="g-result" onClick={()=>go('agents',x.id)}><I n={'terminal'}/><span className="grow">{x.title}<small>{s.devices[x.host].name} · {x.tool}</small></span><I n="right"/></button>)}
  </>
 }
 if(intent==='work'){
 const counts=workCounts(s,tasks)
 return <>
 <p>{counts.working} working · {counts.waiting} need input{counts.offline>0?' · '+counts.offline+' offline':''}</p>
 {tasks.slice(0,5).map(t=><button className="g-result" key={t.id} onClick={()=>go('tasks',t.id)}><Status value={s.live[t.host]?t.status:'offline'} iconOnly/><span className="grow"><b>{t.title}</b><small>{s.devices[t.host].name} · {accounts[t.account].name}{!s.live[t.host]&&' · Offline'}</small></span><I n="right" s={14}/></button>)}
 {s.routines.filter(r=>jobVisible(s,device,r)&&r.active).map(r=><button key={r.id} className="g-result" onClick={()=>go('tasks',null,{taskTab:'scheduled',host:'all',routineId:r.id,detail:true})}><I n="clock"/><span className="grow">{r.title}<small>{r.host&&s.devices[r.host].name+' · '}{scheduleTiming(r)}</small></span><I n="right" s={14}/></button>)}
 <Btn kind="text" onClick={()=>show('usage')}>View agent usage</Btn></>
 }
 if(['terminal','explain','linked'].includes(intent)){
  if(!session&&!q.taskId&&!q.agentId)return <><p>Open a shell directly or choose a session to continue.</p><Btn kind="soft" icon="terminal" onClick={()=>show('newSession',{plain:true})}>New terminal</Btn>
  {s.sessions.filter(x=>sessionVisible(s,device,x)).slice(0,5).map(x=><button key={x.id} className="g-result" onClick={()=>go('agents',x.id)}><I n="terminal"/><span className="grow">{x.title}<small>{s.devices[x.host].name} · {x.tool}</small></span><I n="right"/></button>)}</>
  if(!session&&task)return <><p>There’s no agent attached to {task.title} yet.</p><Btn kind="soft" onClick={()=>show('linkAgent',{task})}>Add agent</Btn></>
  if(!session)return <><p>No session is linked here. You can choose a device and open one.</p><Btn kind="soft" onClick={()=>show('newSession')}>New session</Btn></>
  const pane=session.tabs.find(t=>t.id===q.paneId)||session.tabs[0]
  const output=pane.log.at(-1)
  return <><Host id={session.host}/><h3>{session.title}</h3>
   <p>{!s.live[session.host]?'This computer is offline. The last screen is still here.':intent==='explain'?output?.occupied?'Another shell on '+s.devices[session.host].name+' is using port '+output.occupied+'. Choose a free port to keep both running.':output?'The latest command in '+pane.type+' was “'+output.cmd+'”. Here’s its output.':session.id==='api'?releaseState(s,device)?.summary:session.id==='store'?'The last run passed all 18 tests, including Tokyo, Berlin and New York. The changes are still local.':'This tab has no recent output.':'The original session stays on this computer.'}</p>
   {intent==='explain'&&output&&<div className="g-quote">{output.lines.join('\n')}</div>}
   <Btn kind="soft" icon="terminal" onClick={()=>go('agents',session.id,{terminalOnly:true,paneId:pane.id})}>Open terminal</Btn>
   {session.taskId&&<Btn kind="text" icon="tasks" onClick={()=>go('tasks',session.taskId)}>Open task</Btn>}</>
 }
 return <><p>This preview understands a few requests. Try one of these.</p>{['Which tools are connected to Inbox and Calendar?','What needs my attention?','Find time with Maya','Show agent status'].map(t=><button className="subaction" key={t} onClick={()=>append(t)}>{t}<I n="arrowRight" s={14}/></button>)}</>
}
