import {manualResult} from './work-evidence.js'
import {phrase} from './roadmap-tools.jsx'
import {advanceWork,stillOwner} from './continuation.js'
import {settleTalk,nextTalk} from './terminal-talk.js'
import {settleChecks,nextCheck} from './work-evidence.js'
import {advanceDevUpdate} from './dev-update.js'
import {settleSchedules} from './scheduled-job.js'
import {afterTaskReply} from './automatic-tasks.js'
import {settleMeeting} from './live'
import {settleSourceChecks} from './check-status.js'
import {settleSessionPermissions} from './session-permission.js'
import {Casebook,TrialBar} from './casebook.jsx'
import {caseRoute} from './cases.js'
import {embeddedReview} from './review-copy.js'
import {sampleState,caseView} from './case-seeds.js'
import {phoneMember} from './access.js'
import {hasPro,serviceReady,syncReports} from './plans.js'
import {PlanDialog} from './plans.jsx'
import {clearTransient} from './host-geni.js'
import React,{useEffect,useState,useRef,useCallback} from 'react'
import {createRoot} from 'react-dom/client'
import {calendarPreference,sessionProjects,savePreference,sidebar,sidebarPreference,sidebarWidth,taskListLayout,taskListPreference} from './projects'
import {agentView,kindOf,threadRef,clearTemporaryAccounts} from './mcp'
import {AccountPanel} from './account-panel.jsx'
import {pages,uid,updateTask,agentPane,taskGroup,startTaskTurn,scheduleSample} from './model'
import {art,Btn,Desk,I,useWidth} from './ui'
import {Today,DevicePage} from './today'
import {nextReminder,advanceReminders} from './follow-up.js'
import {releaseState,finishRelease} from './attention'
import {advanceGoal,stepAvailable} from './goals'
import {PreviewBar,WindowBar,Navigation,scenarios,slug} from './navigation'
import {Inbox} from './inbox'
import {Meetings} from './meetings'
import {Agents} from './terminal'
import {ConversationHistory,MeetingRecord} from './conversation-history'
import {GoalDetails} from './goals.jsx'
import {RequestTimer} from './app-control.jsx'
import {settleCommandOffers} from './session-state.js'
import {Teams} from './team-chat.jsx'
import {settleRooms,nextRoom} from './team-chat.js'
import {Tasks} from './tasks'
import {Geni} from './geni'
import {Dialogs} from './dialogs'
import {Guide} from './guide'

const query=new URLSearchParams(location.search)
const savedReview=embeddedReview(document.querySelector('meta[name="astra-review"]')?.content)
const previewName=()=>location.hash.slice(1).split(/[&/]/)[0].toLowerCase().replace(/^queue$/,'checks').replace(/^teams$/,'rooms')
const firstPage=previewName()
const initialMode=id=>id==='plans'?'local':id==='start'?'setup':scenarios.some(([key])=>key===id)?id:
 ['phone','both','two-devices'].includes(id)||['phone','both'].includes(query.get('view'))||matchMedia('(max-width: 640px)').matches?'daily':'local'

function stepAt(id){
 if(initialMode(id)==='setup')return 'setup'
 if(['terminal','offline','history'].includes(id))return 'agents'
 if(['calendar','meeting-prep','live','live-setup'].includes(id))return 'meetings'
 if(['scheduled','suggested','checks'].includes(id))return 'tasks'
 if(['missing','expired','email'].includes(id))return 'inbox'
 if(['phone','both','two-devices'].includes(id))return 'phone'
 return pages.some(([key])=>key===id)?id:'today'
}

const navIds={rooms:'roomId',tasks:'taskId',inbox:'mailId',meetings:'eventId',agents:'agentId',devices:'deviceId'}
const startPage=step=>step==='setup'?'agents':step==='phone'?'today':step
function Workspace({s,change,device,mode,tour,run:runTask,setActive,active,theme,setTheme,onPage,full,setFull,pairedExample}){
 const run=(id,text,answer,group,quote)=>runTask(device,id,text,answer,group??s.tasks.find(t=>t.id===id)?.agent,quote)
 const trial=tour.trial
 const preset=caseView(trial,device)
 const start=startPage(tour.step)
 const mobile=device==='phone'
 const [ref,width]=useWidth(mobile?386:1366)
 const [v,setV]=useState(()=>({page:start,taskId:'export',agentId:tour.step==='setup'?'shell':mode==='offline'?'release':'store',mailId:['daily','local'].includes(mode)&&tour.preview!=='email'?'ship':'launch',eventId:'standup',detail:!mobile||start==='agents'||['email','meeting-prep'].includes(tour.preview),scope:'all',mailbox:'focus',host:'all',taskTab:['scheduled','suggested'].includes(tour.preview)&&start==='tasks'?tour.preview:'all',day:0,calMode:trial?(mobile?'agenda':'week'):calendarPreference(device),calScope:'all',eventOpen:tour.preview==='meeting-prep',agentFilter:'all',mailQuery:'',taskQuery:'',agentQuery:'',...preset.view}))
 const [dialog,setDialog]=useState(()=>preset.dialog||(!active?null:tour.preview==='settings'?{name:'settings'}:tour.preview==='goal'?{name:'roomSetup',verified:true,release:true}:null))
 const [geni,setDockOpen]=useState(!!preset.geni||active&&tour.preview==='checks'||tour.step==='setup'||['geni','history','live','live-setup'].includes(tour.preview))
 const [geniMode,setGeniMode]=useState(!mobile&&['live','live-setup'].includes(tour.preview)?'meeting':'normal')
 const [sourceRef,setSourceRef]=useState(null)
 const [accountPane,setAccountPane]=useState(null)
 function showAccount(page,recipient=null,options={}){
  setDialog(null)
  setDockOpen(true)
  setGeniMode('normal')
  const manage=options.manage||accountPane?.manage&&accountPane.page===page
  setAccountPane({page,recipient,manage,controls:!!options.controls,returnClosed:manage&&(accountPane?.returnClosed??!geni)})
 }
 function backFromAccount(){
  if(accountPane?.item)setAccountPane(p=>({...p,item:null}))
  else if(accountPane?.manage&&accountPane.recipient)showAccount(accountPane.page)
  else if(accountPane?.returnClosed)setGeni(false)
  else setAccountPane(null)
 }
 const [areaOverride,setAreaOverride]=useState(null)
 function openLive(){if(mobile)return;setDialog(null);setGeniMode('meeting');setGeni(true);setFocus(false);setPlan(false)}
 const [request,setRequest]=useState(null)
 const [gwidth,setGwidth]=useState(377)
 const [railSize,setRailSize]=useState(trial?null:sidebarPreference)
 const [taskSize,setTaskSize]=useState(trial?null:taskListPreference)
 const [managingTasks,setManagingTasks]=useState(false)
 const [toast,setToast]=useState(null)
 const [panel,setPanel]=useState(false)
 const [focus,setFocus]=useState(false)
 const [library,setLibrary]=useState(tour.preview==='history'?{}:null)
 const [drag,setDrag]=useState(null)
 const [hiddenWindow,setHiddenWindow]=useState(null)
 const narrow=mobile||width<740
 const singleColumn=['today','devices','rooms'].includes(v.page)||v.page==='agents'&&!panel
 const autoSlim=width<(singleColumn?920:1170)
 // Reserve space for a readable terminal or a list alongside its detail.
 const minMain=singleColumn?540:650
 const overlay=geni&&(narrow||width<(v.page==='tasks'?minMain+sidebar.icons+322:1080))
 const maxDock=Math.min(565,Math.max(322,width-Math.max(752,minMain+(autoSlim||railSize===sidebar.icons?sidebar.icons:sidebar.min))))
 const dock=Math.min(gwidth,maxDock)
 const remain=width-(geni&&!overlay?dock:0)
 const navHidden=focus&&v.page==='agents'
 const railLimit=Math.min(sidebar.max,remain-minMain)
 const preferred=railSize??(autoSlim?sidebar.icons:sidebar.initial)
 const railWidth=narrow||navHidden?0:v.page==='agents'&&panel?sidebar.icons:sidebarWidth(preferred,railLimit)
 const small=railWidth<=sidebar.icons
 const taskPanel=taskListLayout(remain-railWidth,taskSize)
 const taskManager=managingTasks&&geni&&geniMode==='normal'&&v.page==='tasks'&&!library&&!accountPane&&!sourceRef&&!areaOverride
 const navigate=useCallback(p=>{
  setV(old=>({...old,...(typeof p==='function'?p(old):p)}))
 },[])
 const [offer,setOffer]=useState(tour.preview==='plans'&&active?{}:null)
 const show=useCallback((name,args={})=>{
  if(name==='plan')setOffer(args)
  else setDialog({name,...args})
 },[])
 const close=useCallback(()=>setDialog(null),[])
 const blocked=!!(dialog||offer)
 // The assistant and conversation history share one panel.
 // Moving between them never changes the page or the normal terminal selection.
 function setGeni(open){
  setManagingTasks(false)
  setAccountPane(null)
  setLibrary(null)
  if(!open){setSourceRef(null);setAreaOverride(null)}
  setDockOpen(open)
 }
 function browseGeni(options={}){
  setAccountPane(null)
  setDialog(null)
  setLibrary(options)
  setDockOpen(true)
 }
 function backToGeni(){
  setLibrary(library?.record?{section:'live'}:null)
 }
 function go(page,id,{terminalOnly,...extra}={}){
  setDialog(null)
  if(plan&&page!=='agents'){setPlan(false);setGeni(false)}
  setToast(null)
  if(overlay||narrow||library)setGeni(false)
  if(page!==v.page){
   setManagingTasks(false)
   setAccountPane(null)
   if(sourceRef?.page!==page||sourceRef.id!==id)setSourceRef(null)
   setAreaOverride(null)
  }
  setFocus(false);setPanel(page==='agents'&&!id&&!narrow)
  const arg=id?{[navIds[page]]:id}:{}
  if(id&&page==='inbox'){
   const msg=s.inbox.find(m=>m.id===id)
   const keep=v.page==='inbox'&&msg&&(v.scope==='all'||v.scope===msg.account)&&(!v.source||v.source==='all'||v.source===kindOf(msg))
   if(!keep){arg.scope='all';arg.source='all'}
   if(!keep||v.mailId!==id){
    arg.mailbox=s.handled[id]?'handled':s.snoozed[id]?'later':'focus'
    arg.mailQuery=''
   }
   change(d=>{d.seen[id]=true})
  }
  if(page==='tasks'&&(id||extra.taskTab)){arg.host='all';arg.taskTab='all';arg.taskQuery=''}
  if(page==='agents'){
   const linked=id&&s.sessions.find(x=>x.id===id&&(terminalOnly||x.taskId&&['tasks','today','inbox'].includes(v.page)))
   arg.paneId=linked?agentPane(linked)?.id:v.lastPane?.[id||v.agentId]
   arg.host='all';arg.agentFilter='all';arg.agentQuery=''
  }
  if(page==='meetings'){
   arg.eventOpen=!!id
   if(id){
    const event=s.events.find(e=>e.id===id)
    if(v.calScope!=='all'&&v.calScope!==event?.account)arg.calScope='all'
    arg.day=event?.day??0
   }
  }
  navigate({page,detail:!!id||!narrow,openMail:null,...arg,...extra})
 }
 function select(key,id){
  navigate({[key]:id,detail:true})
  if(key==='mailId')change(d=>{d.seen[id]=true})
 }
 function currentThread(){
  if(narrow&&!v.detail)return null
  if(v.page==='inbox')return threadRef(s,'inbox',v.mailId)
  if(v.page==='meetings'&&(v.eventOpen||v.calMode==='agenda'))return threadRef(s,'meetings',v.eventId)
  return null
 }
 // Only an explicit item action targets a thread. Selecting an item in the
 // list must never change the recipient of a question being composed.
 function ask(text,options={}){
  setDialog(null);setGeni(true);setFocus(false);setPlan(false)
  setManagingTasks(!!options.manageTasks)
  const ref=options.sourceRef||(options.mailId?threadRef(s,'inbox',options.mailId):options.eventId?threadRef(s,'meetings',options.eventId):null)
  setAreaOverride(options.areaPage||null)
  setSourceRef(ref)
  setGeniMode('normal')
  if((options.mailId||options.eventId)&&!ref){setRequest(null);notify('Reopen the item to check its access.');return}
  if(text)setRequest({id:uid(),text,...options})
 }
 function toggleGeni(){if(!geni&&!s.call&&['inbox','meetings'].includes(v.page))setGeniMode('normal');setGeni(!geni);setFocus(false)}
 const notify=useCallback((text,action,label='Undo')=>setToast({text,action,label}),[])
 useEffect(()=>{if(!toast)return;const t=setTimeout(()=>setToast(null),toast.action?5600:2900);return()=>clearTimeout(t)},[toast])
 useEffect(()=>{
  if(!active||hiddenWindow||mobile&&(!s.live.phone||!phoneMember(s)))return
  const handle=e=>{
   if(document.querySelector('.guide-veil')?.offsetWidth||e.target.closest('.trial-bar'))return
   if(blocked){
    // A conditional action such as Unlink can remove the focused button.
    if(e.target===document.body&&e.key==='Escape'){e.preventDefault();offer?setOffer(null):close()}
    if(e.target===document.body&&e.key==='Tab'){
     e.preventDefault()
     ref.current?.querySelector(offer?'.offer-modal button:not(:disabled)':'.modal button:not(:disabled)')?.focus()
    }
    return
   }
   const typing=e.target.matches('input,select,textarea,[contenteditable=true]')
   const inTerminal=e.target.matches('.prompt input,.prompt textarea')
   if((e.metaKey||e.ctrlKey)&&((e.key.toLowerCase()==='k'&&!inTerminal)||(e.key.toLowerCase()==='p'&&e.shiftKey))){
    e.preventDefault();show('palette');return
   }
   if(e.altKey&&e.key.toLowerCase()==='g'){e.preventDefault();toggleGeni();return}
   if(e.key==='Escape'){
    if(accountPane)backFromAccount()
    else if(library)backToGeni()
    else if(geni)setGeni(false)
    else if(focus)setFocus(false)
    else if(narrow&&v.detail&&!typing)navigate({detail:false})
    else e.target.blur?.()
   }
   if(typing)return
   if(e.altKey&&'1234567'.includes(e.key)){e.preventDefault();go(pages[+e.key-1][0])}
   else if(e.key==='/'&&!e.metaKey&&!e.ctrlKey){e.preventDefault();show('palette')}
  }
  window.addEventListener('keydown',handle)
  return()=>window.removeEventListener('keydown',handle)
 })
 const [plan,setPlan]=useState(tour.step==='setup')
 const configured=Object.values(s.bindings).some(b=>Object.values(b).some(Boolean))
 useEffect(()=>{
  if(plan&&configured){setPlan(false);setGeni(false)}
 },[configured,plan])
 const upcoming=useRef(tour)
 useEffect(()=>{
  if(upcoming.current===tour)return
  upcoming.current=tour
  setOffer(null)
  setHiddenWindow(null)
  setGeni(false);setPlan(false);setRequest(null)
  const id=start==='agents'?(mode==='offline'?'release':'store'):start==='inbox'?(['daily','local'].includes(mode)?'ship':'launch'):null
  go(start,id,start==='tasks'?{taskTab:'all',host:'all',taskQuery:''}:{})
 },[tour])
 useEffect(()=>{
  if(active&&(!mobile||phoneMember(s)))onPage(v.page)
 },[v.page,active])
 useEffect(()=>{
  if(narrow&&!mobile&&!['agents','today','devices'].includes(v.page)&&!['email','meeting-prep'].includes(tour.preview))navigate({detail:false})
 },[narrow])
 const resizeRail=useCallback(value=>{
  const next=sidebarWidth(value,railLimit)
  if(next>sidebar.icons)setPanel(false)
  setRailSize(next)
 },[railLimit])
 function railKeys(e){
  const sizes={Home:sidebar.icons,End:railLimit,ArrowLeft:railWidth<=sidebar.min?sidebar.icons:Math.max(sidebar.min,railWidth-16),ArrowRight:small?sidebar.min:railWidth+16}
  if(!Object.hasOwn(sizes,e.key))return
  e.preventDefault()
  resizeRail(sizes[e.key])
 }
 function startDrag(e,side,w){
  if(e.button!==0||!e.isPrimary)return
  e.preventDefault()
  e.currentTarget.setPointerCapture(e.pointerId)
  setDrag({side,w,x:e.clientX,id:e.pointerId})
 }
 const resizeTasks=useCallback(value=>{
  setTaskSize(Math.max(taskPanel.min,Math.min(taskPanel.max,Math.round(value))))
 },[taskPanel.min,taskPanel.max])
 function taskListKeys(e){
  const sizes={Home:taskPanel.min,End:taskPanel.max,ArrowLeft:taskPanel.width-16,ArrowRight:taskPanel.width+16}
  if(!Object.hasOwn(sizes,e.key)&&e.key!=='Enter')return
  e.preventDefault()
  if(e.key==='Enter')setTaskSize(null)
  else resizeTasks(sizes[e.key])
 }
 const taskDivider=!narrow&&v.page==='tasks'&&taskPanel.max>taskPanel.min&&
  <div className={'rail-divider task-divider'+(drag?.side==='tasks'?' resizing':'')} role="separator" tabIndex={0}
   aria-label="Resize task list" aria-orientation="vertical" aria-valuemin={taskPanel.min} aria-valuemax={taskPanel.max}
   aria-valuenow={taskPanel.width} aria-valuetext={taskPanel.width+' pixels'} title="Drag to resize task list · Double-click to reset"
   onPointerDown={e=>startDrag(e,'tasks',taskPanel.width)} onKeyDown={taskListKeys} onDoubleClick={()=>setTaskSize(null)}/>
 useEffect(()=>{
  if(!drag)return
  const move=e=>{
   if(e.pointerId!==drag.id)return
   const dx=e.clientX-drag.x
   if(drag.side==='rail')resizeRail(drag.w+dx)
   else if(drag.side==='tasks')resizeTasks(drag.w+dx)
   else setGwidth(Math.max(322,Math.min(maxDock,drag.w-dx)))
  }
  const stop=()=>setDrag(null)
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',stop);window.addEventListener('pointercancel',stop);window.addEventListener('blur',stop)
  return()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',stop);window.removeEventListener('pointercancel',stop);window.removeEventListener('blur',stop)}
 },[drag,maxDock,resizeRail,resizeTasks])
 useEffect(()=>{
  if(!trial&&!mobile&&!drag)savePreference('sidebar',railSize)
 },[mobile,railSize,drag])
 useEffect(()=>{
  if(!trial&&!mobile&&!drag)savePreference('taskList',taskSize)
 },[mobile,taskSize,drag,trial])
 const phoneOffline=mobile&&!s.live.phone
 if(mobile&&!phoneMember(s))return <section className="workspace phone phone-welcome" aria-label="Paired phone">
  <div className="offline-screen">
   <I n="both" s={34}/>
   <h2>{!s.prefs.shared.signedIn?'Signed out':!serviceReady(s)?'Remote access paused':s.membership.pending?'Waiting for approval':'Pair this phone'}</h2>
   {serviceReady(s)&&s.membership.pending&&<b>{phrase(s.membership.version)}</b>}
   <p>{!s.prefs.shared.signedIn?'Sign in on your computer to use the shared workspace.':!hasPro(s)?'Remote access uses Togle Pro. Review Account & plan on your computer.':!s.plan.online?'The connection service is unavailable. Your computer keeps working.':s.membership.pending?'Check that “'+s.devices.phone.name+'” matches the request on '+s.devices.pc.name+'.':'On '+s.devices.pc.name+', open Devices → Add device. Choose Phone to pair this screen.'}</p>
   {!trial&&!s.membership.pending&&<Btn kind="soft" onClick={pairedExample}>Load paired example</Btn>}
   <small>Sample phone · No sign-in code required</small>
  </div>
 </section>
 const ctx={taskManager,trial:!!trial,s,v,change,locations:sessionProjects(s,device).folders,navigate,go,select,show,close,dialog,geni,setGeni,geniMode,setGeniMode,openLive,toggleGeni,browseGeni,ask,request,setRequest,sourceRef:accountPane?.item||sourceRef,setSourceRef,currentThread,accountPane,setAccountPane,showAccount,backFromAccount,areaOverride,setAreaOverride,notify,device,mobile,narrow,small,width,remain,railWidth,run,plan,setPlan,focus,setFocus,panel,setPanel,theme,setTheme}
 const App={rooms:Teams,today:Today,devices:DevicePage,inbox:Inbox,agents:Agents,meetings:Meetings,tasks:Tasks}[v.page]
 return <Desk.Provider value={ctx}><section aria-label={mobile?'Paired phone':'Desktop workspace'} className={['workspace',device,narrow?'narrow':'',small?'slim':'',remain-railWidth<863?'tight':'',geni?'geni-on':'',drag?'drag':'',navHidden?'focus-only':'',v.detail?'detail-on':'list-on',!panel?'no-panel':''].join(' ')} ref={ref} style={{'--gw':dock+'px','--rail-width':railWidth+'px','--terminal-size':s.prefs[device].terminalSize+'px'}} onPointerDownCapture={e=>{setActive(device);if(toast&&!toast.action&&!e.target.closest('.toast'))setToast(null)}} onFocusCapture={()=>setActive(device)}>
 {phoneOffline&&<div className="offline-screen"><I n="offline" s={28}/><h2>Phone offline</h2><p>Reconnect to see updates or control a session. Your computers keep running.</p><button className="btn primary" onClick={()=>change(d=>{d.live.phone=true})}>Reconnect phone</button></div>}
 {!mobile&&(hiddenWindow?
 <div className="window-rest"><button className="btn outline" onClick={()=>setHiddenWindow(null)}><img src={art.icon} width="18" alt=""/>{hiddenWindow==='closed'?'Reopen Togle':'Restore Togle'}</button></div>:
 <WindowBar full={full} setFull={setFull} hide={state=>{setFull(false);setHiddenWindow(state)}}/>)}
 <div className="window-body" hidden={!!hiddenWindow}>
 <div className="work-row" inert={blocked||overlay||phoneOffline?true:undefined}>
 {!narrow&&!navHidden&&<Navigation/>}
 {railWidth>0&&railLimit>=sidebar.min&&<div className={'rail-divider'+(drag?.side==='rail'?' resizing':'')} role="separator" tabIndex={0}
  aria-label="Resize sidebar" aria-orientation="vertical" aria-valuemin={sidebar.icons} aria-valuemax={railLimit} aria-valuenow={railWidth}
  aria-valuetext={small?'Icons only':railWidth+' pixels'} title="Drag to resize sidebar · Double-click to reset"
  onPointerDown={e=>startDrag(e,'rail',railWidth)} onKeyDown={railKeys} onDoubleClick={()=>{setPanel(false);setRailSize(null)}}/>}
 <main className={'main page-'+v.page}><App {...(v.page==='tasks'?{width:taskPanel.width,divider:taskDivider}:{})}/></main>
 </div>
 {narrow&&!navHidden&&!overlay&&!phoneOffline&&<div className="phone-strip" inert={blocked?true:undefined}><Navigation/></div>}
 {overlay&&<div className="panelveil" onClick={()=>setGeni(false)}/>}
 <div className={'dock '+(overlay?'overlay':'')} hidden={!geni||phoneOffline} inert={blocked?true:undefined}>
 {!overlay&&geni&&maxDock>322&&<div className={'sizer'+(drag?.side==='geni'?' resizing':'')} role="separator" aria-label="Resize Ask Geni" tabIndex={0} aria-orientation="vertical" aria-valuenow={dock} aria-valuemin={322} aria-valuemax={maxDock} onPointerDown={e=>startDrag(e,'geni',dock)} onDoubleClick={()=>setGwidth(377)} onKeyDown={e=>{if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();setGwidth(Math.max(322,Math.min(maxDock,dock+(e.key==='ArrowLeft'?16:-16))))}}}/>}
 <Geni hidden={!!(accountPane?!accountPane.item:library)}/>
 <AccountPanel fromLibrary={!!library}/>
 {library?.plan?!accountPane&&<GoalDetails {...library.plan} back={backToGeni}/>:
  library?.record?!accountPane&&<MeetingRecord id={library.record} back={backToGeni}/>:
  library&&<ConversationHistory {...library} hidden={!!accountPane} back={backToGeni}/>}
 </div>
 </div>
 {dialog&&!phoneOffline&&<div className="dialog-layer" hidden={!!offer}><Dialogs key={dialog.name}/></div>}
 {offer&&!phoneOffline&&<PlanDialog {...offer} close={()=>setOffer(null)}/>}
 {toast&&!phoneOffline&&!hiddenWindow&&<div className="toast" role="status"><I n="checkCircle" s={16}/><span>{toast.text}</span>{toast.action&&<button onClick={()=>{setToast(null);toast.action()}}>{toast.label}</button>}<button title="Dismiss" aria-label="Dismiss notification" onClick={()=>setToast(null)}><I n="smallX" s={16}/></button></div>}
 </section></Desk.Provider>
}

// One timer per approved step, independent of which workspace is visible.
function GoalTimer({goal,s,change}){
 const {phase,id}=goal
 const enabled=stepAvailable(s,goal)
 useEffect(()=>{
  if(!enabled)return
  const timer=setTimeout(()=>change(d=>advanceGoal(d,id,phase)),3600)
  return ()=>clearTimeout(timer)
 },[enabled,id,phase,change])
 return null
}
function Preview({trial,hidden=false,openCases,returnToCase,restart,guide=false,setGuide,theme,setTheme}){
 const initial=trial?.entry||firstPage
 const modeStart=trial?(trial.mode||(['start','offline','failed','expired','missing'].includes(initial)?initialMode(initial):'daily')):initialMode(initial)
 const entry=stepAt(initial)
 const [mode,setMode]=useState(modeStart), [key,setKey]=useState(0)
 const [layout,layoutTo]=useState(trial?trial.layout:initial==='plans'?'desk':['both','two-devices'].includes(initial)?'both':initial==='phone'?'phone':['both','phone'].includes(query.get('view'))?query.get('view'):matchMedia('(max-width: 640px)').matches?'phone':'desk')
 const [active,setActive]=useState(layout==='phone'?'phone':'desk')
 const [sample,setS]=useState(()=>sampleState(modeStart,initial,layout,trial))
 const currentSample=useRef(sample)
 const s=React.useMemo(()=>agentView(sample),[sample])
 const phoneState=React.useMemo(()=>agentView(sample,'phone'),[sample])


 const [full,setFull]=useState(!trial&&query.get('view')==='full')
 const [tour,setTour]=useState({step:entry,preview:initial,trial})
 const [step,setStep]=useState(entry)
 const timers=useRef({})
 useEffect(()=>()=>Object.values(timers.current).forEach(clearTimeout),[])
 // A review can be open on both screens. Check the latest committed model
 // synchronously so only the accepted action can close or report success.
 const change=useCallback(fn=>{
  const next=structuredClone(currentSample.current)
  const accepted=fn(next)
  settleSourceChecks(next)
  clearTransient(next)
  clearTemporaryAccounts(next)
  settleCommandOffers(next)
  settleSessionPermissions(next)
  settleRooms(next)
  settleTalk(next)
  settleChecks(next)
  advanceDevUpdate(next)
  settleMeeting(next)
  syncReports(next)
  currentSample.current=next
  setS(next)
  return accepted
 },[])
 const due=Math.min(nextRoom(sample),nextTalk(sample),nextCheck(sample),sample.devUpdate?.due??Infinity)
 useEffect(()=>scheduleSample(due,()=>change(()=>{})),[change,due,key])
 const setLayout=view=>{layoutTo(view);setActive(view==='phone'?'phone':'desk');if(step==='phone'&&view==='desk')setStep('today')}
 function reset(scenario=mode,next=scenario==='setup'?'setup':scenario==='offline'?'agents':['local','daily','failed'].includes(scenario)?'today':'inbox',preview){
  Object.values(timers.current).forEach(clearTimeout);timers.current={}
  currentSample.current=sampleState(scenario,preview,layout)
  setS(currentSample.current);setMode(scenario);setStep(next);setTour({step:next,preview});setKey(k=>k+1)
 }
 // One clock per workspace. Phone and desktop never advance separate copies.
 const timed=s.routines.some(r=>r.kind==='job'&&r.active&&r.next)
 useEffect(()=>{
  if(!timed)return
  const tick=()=>{
   const now=Date.now()
   change(d=>settleSchedules(d,now))
  }
  const timer=setTimeout(tick,60000-(Date.now()-s.clockOrigin)%60000)
  return ()=>clearTimeout(timer)
 },[timed,s.routines,s.clockOrigin,key])
 // Same example clock as the scheduled jobs. The deadline is tied to Maya’s
 // message and shared once across views, independent of staging availability.
 const reminder=nextReminder(s)
 useEffect(()=>{
  if(!Number.isFinite(reminder))return
  const timer=setTimeout(()=>change(d=>advanceReminders(d,reminder)),Math.max(0,s.clockOrigin+(reminder-555)*60000-Date.now()))
  return()=>clearTimeout(timer)
 },[reminder,s.clockOrigin,key,change])
 const interrupted=s.tasks.find(t=>t.id==='checkout')
 const resume=interrupted?.handoff?.schedule&&stillOwner(s,interrupted)?interrupted.handoff:null
 useEffect(()=>{
  if(!resume)return
  const timer=setTimeout(()=>change(d=>advanceWork(d,'desk',resume.rev,'resume')),Math.max(1,resume.reset-Date.now()+5))
  return()=>clearTimeout(timer)
 },[resume?.reset,resume?.rev,key,change])
 const watch=s.release.watch
 const watching=watch&&releaseState(s,watch.device)?.watching
 useEffect(()=>{
  if(!watching)return
  const timer=setTimeout(()=>change(d=>{
   if(d.release.watch&&releaseState(d,d.release.watch.device)?.watching)finishRelease(d)
  }),6500)
  return()=>clearTimeout(timer)
 },[watching,watch?.version,key])
 const run=(device,id,text,answer,expectedGroup,quote)=>{
  const job=uid()
  if(!change(d=>startTaskTurn(d,device,id,expectedGroup,text,job,quote)))return false
  timers.current[job]=setTimeout(()=>{
   delete timers.current[job]
   const next=change(d=>{
   const t=d.tasks.find(t=>t.id===id)
   if(t?.job!==job||t.status!=='working')return
   if(!d.live[t.host]||taskGroup(d,t)?.id!==expectedGroup){updateTask(d,id,{status:'waiting',job:null,progress:null});return afterTaskReply(d,t.host,id,expectedGroup)}
   const proof=manualResult(d,t,taskGroup(d,t),text)
   const observed=!!(answer||proof||id==='review'&&['Returning users','First-time visitors'].includes(text))
   const body=proof?.summary||answer||(id==='review'&&text==='Returning users'?'I’d lead with “Pick up where you left off” and show the last project.':id==='review'&&text==='First-time visitors'?'I’d lead with “Start your first project”. It gives new visitors a clear next step.':id==='export'?'The existing local report covers three example exports and 18 tests on 3bf18a2 at 9:08 AM. No additional check ran.':'Request received. No matching check ran in this example. The result is still unverified.')
   const echo=agentPane(taskGroup(d,t))?.log.find(line=>line.job===job)
   if(echo)echo.lines=[body]
   updateTask(d,id,{status:observed||t.proof?.source?'ready':'waiting',proof:proof||t.proof,job:null,progress:null,log:[...t.log,{by:'agent',text:body}]})
   return afterTaskReply(d,t.host,id,expectedGroup)
   })
   if(next?.delivery)run(next.device,next.delivery.taskId,next.delivery.text,undefined,next.delivery.groupId)
  },2600)
  return true
 }
 useEffect(()=>{
  if(hidden||trial)return
  const shortcuts=e=>{if(full&&e.key==='Escape'&&!document.querySelector('.modal,.geni-on,.focus-only'))setFull(false)}
  window.addEventListener('keydown',shortcuts)
  return()=>window.removeEventListener('keydown',shortcuts)
 },[full,hidden,trial])
 function jump(where,view){
  const scenario=scenarios.some(([k])=>k===where)?where:null
  const next=scenario&&scenario!=='setup'?scenario==='offline'?'agents':scenario==='failed'?'today':'inbox':where
  setGuide(false)
  if(typeof view==='string')setLayout(view)
  else if(next==='phone')setLayout(matchMedia('(max-width: 700px)').matches?'phone':'both')
  else if(step==='phone'&&layout==='both')setLayout('desk')
  if(['history','live-setup'].includes(where)){
   history.replaceState(null,'','#'+where)
   reset(['local','setup'].includes(mode)&&!guide?'local':'daily',stepAt(where),where)
   return
  }
  if(scenario||guide||mode==='setup'&&!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean)))reset(scenario||(guide?'daily':'local'),next)
  else {setStep(next);setTour({step:next})}
 }
 function onPage(page){
  if(page==='today'&&tour.step==='phone'&&layout!=='desk'){setStep('phone');return}
  if(page==='agents'&&tour.step==='setup'&&mode==='setup'&&step==='setup')return
  setStep(page)
 }
 useEffect(()=>{
  if(trial||hidden)return
  const hash=guide?(location.hash==='#research/roadmap'?'research/roadmap':'research'):step==='phone'&&layout==='both'?'both':(step==='inbox'&&['expired','missing'].includes(mode)||step==='agents'&&mode==='offline'||step==='today'&&mode==='failed')?mode:slug(step)
  if(!guide&&['live','live-setup','settings','goal','history','checks','meeting-prep','scheduled','suggested','email'].includes(tour.preview)&&previewName()===tour.preview&&step===tour.step)return
  if(location.hash!=='#'+hash)history.replaceState(null,'','#'+hash)
 },[step,guide,mode,layout,tour,hidden,trial])
 useEffect(()=>{
  if(trial)return
  const openLink=()=>{
   if(caseRoute(location.hash))return
   const id=previewName()
   setFull(false)
   if(id==='research'||id==='guide'){setGuide(true);return}
   setGuide(false)
   if(stepAt(id)==='phone')setLayout(id==='phone'?'phone':'both')
   reset(initialMode(id),stepAt(id),id)
  }
  window.addEventListener('hashchange',openLink)
  return()=>window.removeEventListener('hashchange',openLink)
 },[])
 useEffect(()=>{
  if(mode==='setup'&&Object.values(s.bindings).some(b=>Object.values(b).some(Boolean)))setMode('local')
 },[mode,s.bindings])
 return <div hidden={hidden} inert={hidden?true:undefined} className={'preview '+layout+'-view '+(full&&!guide?'fullscreen':'')}>
 <RequestTimer sample={sample} change={change}/>
 {s.goals.map(g=><GoalTimer key={g.id} goal={g} s={s} change={change}/>)}
 {trial?<TrialBar {...{trial,layout,setLayout,restart,returnToCase}}/>:<PreviewBar {...{step,jump,layout,setLayout,mode,reset,theme,setTheme,guide,setGuide,setFull,openCases}}/>}
 <div className="devices-preview" hidden={guide} inert={guide?true:undefined}>
 {['desk','phone'].map(device=><div key={device} className={'frame frame-'+device}>
 {device==='phone'&&<div className="phone-status"><b>{s.previewTime===885?'2:45':s.previewTime===870?'2:30':'9:15'}</b><span/><svg viewBox="0 0 54 14" width="54" height="14" aria-hidden="true"><path fill="currentColor" d="M1 12V9h2v3zm4 0V7h2v5zm4 0V5h2v7zm4 0V2h2v10zM18 5q7-6 14 0l-7 7zM36 4h13v6H36zM52 5h2v4h-2z"/><rect x="34.5" y="2.5" width="17" height="9" rx="2" stroke="currentColor" fill="none"/></svg></div>}
 <Workspace pairedExample={()=>reset('daily','phone')} {...{s:device==='phone'?phoneState:s,change,mode,device,run,theme,setTheme,setActive,tour,onPage,full,setFull}} active={!hidden&&!guide&&device===active} key={device==='phone'?key+'-'+s.membership.version:key} />
 </div>)}
 </div>
 <footer className="previewfoot" hidden={guide||!!trial}><button className="design-index" onClick={()=>openCases('rules')}>Product decisions <I n="arrowNE" s={13}/></button><span><span className="swipe">Swipe between devices · </span>Sample data · Nothing is sent or run</span><button onClick={()=>setGuide(true)}>Explore the research <I n="arrowNE" s={13}/></button></footer>
 {full&&!guide&&layout==='phone'&&<button className="show-preview" onClick={()=>setFull(false)} title="Show preview controls" aria-label="Show preview controls"><I n="chevron" s={14}/></button>}
 {guide&&<Guide close={()=>setGuide(false)} jump={jump} openCases={openCases}/>}
 </div>
}
function Astra(){
 // A standalone walkthrough may open directly in a case. Explicit links
 // and the reader’s saved review always take precedence.
 const [book,setBook]=useState(()=>caseRoute(location.hash)||(!location.hash&&savedReview?{id:savedReview.selected,run:false}:
  !location.hash?caseRoute(document.getElementById('app')?.dataset.entry||''):null))
 const [guide,setGuide]=useState(firstPage==='research'||firstPage==='guide')
 const [theme,setTheme]=useState(query.get('theme')==='light'?'light':'dark')
 const [trialTheme,setTrialTheme]=useState(null)
 const activeTheme=book?.run&&trialTheme||theme
 const [notes,setNotes]=useState(savedReview?.entries||{})
 const [last,setLast]=useState(null)
 const origin=useRef(book?'#today':location.hash)
 function openCases(id=last,run=false){
  setTrialTheme(null)
  if(!book)origin.current=location.hash
  const hash=run?'#try/'+id:id?'#cases/'+id:'#cases'
  history.replaceState(null,'',hash)
  setBook(caseRoute(hash))
  if(id)setLast(id)
 }
 function returnTo(page){
  setTrialTheme(null)
  setBook(null)
  setGuide(page==='research')
  history.replaceState(null,'',page==='research'?'#research':origin.current||'#today')
 }
 useEffect(()=>{
  const follow=()=>{setTrialTheme(null);setBook(caseRoute(location.hash))}
  window.addEventListener('hashchange',follow)
  return()=>window.removeEventListener('hashchange',follow)
 },[])
 useEffect(()=>{
  const system=matchMedia('(prefers-color-scheme: dark)')
  const paint=()=>{document.documentElement.dataset.theme=activeTheme==='system'?(system.matches?'dark':'light'):activeTheme}
  paint();system.addEventListener('change',paint)
  return()=>system.removeEventListener('change',paint)
 },[activeTheme])
 return <>
  <Preview hidden={!!book} {...{guide,setGuide,theme,setTheme,openCases}}/>
  {book&&<Casebook {...{book,openCases,notes,setNotes,theme,setTheme,returnTo}} renderTrial={(trial,restart,round)=>
   <Preview key={trial.id+':'+round} trial={trial} restart={()=>{setTrialTheme(null);restart()}} theme={activeTheme} setTheme={setTrialTheme} returnToCase={()=>openCases(trial.id)}/>
  }/>}
 </>
}
createRoot(document.getElementById('app')).render(<Astra/>)
