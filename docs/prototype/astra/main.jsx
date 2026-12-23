import {startMeeting} from './live'
import React,{useEffect,useState,useRef,useCallback} from 'react'
import {createRoot} from 'react-dom/client'
import {calendarPreference,loadPins,savePreference,sidebar,sidebarPreference,sidebarWidth} from './projects'
import {agentView} from './mcp'
import {seed,pages,uid,updateTask,agentPane,taskGroup} from './model'
import {art,Desk,I,useWidth} from './ui'
import {Today,DevicePage} from './today'
import {releaseState,finishRelease} from './attention'
import {PreviewBar,WindowBar,Navigation,scenarios,slug} from './navigation'
import {Inbox} from './inbox'
import {Meetings} from './meetings'
import {Agents} from './terminal'
import {Tasks} from './tasks'
import {Geni} from './geni'
import {Dialogs} from './dialogs'
import {Guide} from './guide'

const query=new URLSearchParams(location.search)
const initial=location.hash.slice(1).split(/[&/]/)[0].toLowerCase()
const initialMode=id=>id==='start'?'setup':scenarios.some(([key])=>key===id)?id:'daily'
const modeStart=initialMode(initial)
function stepAt(id){
 if(initialMode(id)==='setup')return 'setup'
 if(['terminal','offline'].includes(id))return 'agents'
 if(['calendar','meeting-prep','live'].includes(id))return 'meetings'
 if(id==='scheduled')return 'tasks'
 if(['missing','expired','email'].includes(id))return 'inbox'
 if(['phone','both','two-devices'].includes(id))return 'phone'
 return pages.some(([key])=>key===id)?id:'today'
}
const entry=stepAt(initial)
const navIds={tasks:'taskId',inbox:'mailId',meetings:'eventId',agents:'agentId',devices:'deviceId'}
const startPage=step=>step==='setup'?'agents':step==='phone'?'today':step
function Workspace({s,change,pins,setPins,device,mode,tour,run,setActive,active,theme,setTheme,onPage,full,setFull}){
 const start=startPage(tour.step)
 const mobile=device==='phone'
 const [ref,width]=useWidth(mobile?386:1366)
 const [v,setV]=useState(()=>({page:start,taskId:'export',agentId:tour.step==='setup'?'shell':mode==='offline'?'release':'store',mailId:mode==='daily'&&initial!=='email'?'ship':'launch',eventId:'standup',detail:!mobile||start==='agents'||['email','meeting-prep'].includes(initial),scope:'all',mailbox:'focus',host:'all',taskTab:initial==='scheduled'&&start==='tasks'?'scheduled':'all',day:0,calMode:calendarPreference(device),calScope:'all',eventOpen:initial==='meeting-prep',agentFilter:'all',mailQuery:'',taskQuery:'',agentQuery:''}))
 const [dialog,setDialog]=useState(()=>tour.preview==='settings'?{name:'settings'}:null)
 const [geni,setGeni]=useState(tour.step==='setup'||tour.preview==='geni'||tour.preview==='live')
 const [geniMode,setGeniMode]=useState(!mobile&&tour.preview==='live'?'meeting':'normal')
 function openLive(){if(mobile)return;setDialog(null);setGeniMode('meeting');setGeni(true);setFocus(false);setPlan(false)}
 const [request,setRequest]=useState(null)
 const [gwidth,setGwidth]=useState(377)
 const [railSize,setRailSize]=useState(sidebarPreference)
 const [toast,setToast]=useState(null)
 const [panel,setPanel]=useState(false)
 const [focus,setFocus]=useState(false)
 const [drag,setDrag]=useState(null)
 const [hiddenWindow,setHiddenWindow]=useState(null)
 const narrow=mobile||width<740
 const overlay=geni&&(narrow||width<1080)
 const dock=Math.min(gwidth,Math.max(322,width-752))
 const remain=width-(geni&&!overlay?dock:0)
 // Keep the rail stable while the user drags Geni across a layout breakpoint.
 const availableWidth=geni&&!overlay?width-Math.min(565,width-752):width
 const autoSlim=availableWidth<(['today','devices','agents'].includes(v.page)?920:1170)
 const navHidden=focus&&v.page==='agents'
 const railLimit=Math.min(sidebar.max,remain-670)
 const preferred=railSize??(autoSlim?sidebar.icons:sidebar.initial)
 const railWidth=narrow||navHidden?0:v.page==='agents'&&panel?sidebar.icons:sidebarWidth(preferred,railLimit)
 const small=railWidth<=sidebar.icons
 const navigate=useCallback(p=>setV(old=>({...old,...(typeof p==='function'?p(old):p)})),[])
 const show=useCallback((name,args={})=>setDialog({name,...args}),[])
 const close=useCallback(()=>setDialog(null),[])
 function go(page,id,extra={}){
  setDialog(null);setToast(null)
  if(overlay||narrow)setGeni(false)
  setFocus(false);setPanel(page==='agents'&&!id&&!narrow)
  const arg=id?{[navIds[page]]:id}:{}
  if(id&&page==='inbox'){
   arg.scope='all';arg.source='all';arg.mailbox=s.handled[id]?'handled':s.snoozed[id]?'later':'focus';arg.mailQuery=''
   change(d=>{d.seen[id]=true})
  }
  if(id&&page==='tasks'){arg.host='all';arg.taskTab='all';arg.taskQuery=''}
  if(page==='agents'){
   const linked=id&&['tasks','today','inbox'].includes(v.page)&&s.sessions.find(x=>x.id===id&&x.taskId)
   arg.paneId=linked?agentPane(linked)?.id:null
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
  navigate({page,detail:!!id||!narrow,...arg,...extra})
 }
 function select(key,id){
  navigate({[key]:id,detail:true})
  if(key==='mailId')change(d=>{d.seen[id]=true})
 }
 function ask(text,options={}){
  setDialog(null);setGeni(true);setFocus(false);setPlan(false)
  if(text)setGeniMode('normal')
  if(text)setRequest({id:uid(),text,...options})
 }
 function toggleGeni(){setGeni(g=>!g);setFocus(false)}
 const notify=useCallback((text,action,label='Undo')=>setToast({text,action,label}),[])
 useEffect(()=>{if(!toast)return;const t=setTimeout(()=>setToast(null),toast.action?5600:2900);return()=>clearTimeout(t)},[toast])
 useEffect(()=>{
  if(!active||hiddenWindow||mobile&&!s.live.phone)return
  const handle=e=>{
   if(document.querySelector('.guide-veil'))return
   if(dialog)return
   const typing=e.target.matches('input,select,textarea,[contenteditable=true]')
   const inTerminal=e.target.matches('.prompt input')
   if((e.metaKey||e.ctrlKey)&&((e.key.toLowerCase()==='k'&&!inTerminal)||(e.key.toLowerCase()==='p'&&e.shiftKey))){
    e.preventDefault();show('palette');return
   }
   if(e.altKey&&e.key.toLowerCase()==='g'){e.preventDefault();toggleGeni();return}
   if(e.key==='Escape'){
    if(geni)setGeni(false)
    else if(focus)setFocus(false)
    else if(narrow&&v.detail&&!typing)navigate({detail:false})
    else e.target.blur?.()
   }
   if(typing)return
   if(e.altKey&&'123456'.includes(e.key)){e.preventDefault();go(pages[+e.key-1][0])}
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
  setHiddenWindow(null)
  setGeni(false);setPlan(false);setRequest(null)
  const id=start==='agents'?(mode==='offline'?'release':'store'):start==='inbox'?(mode==='daily'?'ship':'launch'):null
  go(start,id,start==='tasks'?{taskTab:'all',host:'all',taskQuery:''}:{})
 },[tour])
 useEffect(()=>{
  if(active)onPage(v.page)
 },[v.page,active])
 useEffect(()=>{
  if(narrow&&!mobile&&!['agents','today','devices'].includes(v.page)&&!['email','meeting-prep'].includes(initial))navigate({detail:false})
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
 useEffect(()=>{
  if(!drag)return
  const move=e=>{
   if(e.pointerId!==drag.id)return
   const dx=e.clientX-drag.x
   if(drag.side==='rail')resizeRail(drag.w+dx)
   else setGwidth(Math.max(322,Math.min(width-752,565,drag.w-dx)))
  }
  const stop=()=>setDrag(null)
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',stop);window.addEventListener('pointercancel',stop);window.addEventListener('blur',stop)
  return()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',stop);window.removeEventListener('pointercancel',stop);window.removeEventListener('blur',stop)}
 },[drag,width,resizeRail])
 useEffect(()=>{
  if(!mobile&&!drag)savePreference('sidebar',railSize)
 },[mobile,railSize,drag])
 const phoneOffline=mobile&&!s.live.phone
 const ctx={s,v,change,pins,setPins,navigate,go,select,show,close,dialog,geni,setGeni,geniMode,setGeniMode,openLive,toggleGeni,ask,request,setRequest,notify,device,mobile,narrow,small,width,remain,railWidth,run,plan,setPlan,focus,setFocus,panel,setPanel,theme,setTheme}
 const App={today:Today,devices:DevicePage,inbox:Inbox,agents:Agents,meetings:Meetings,tasks:Tasks}[v.page]
 return <Desk.Provider value={ctx}><section aria-label={mobile?'Paired phone':'Desktop workspace'} className={['workspace',device,narrow?'narrow':'',small?'slim':'',remain-railWidth<863?'tight':'',geni?'geni-on':'',drag?'drag':'',navHidden?'focus-only':'',v.detail?'detail-on':'list-on',!panel?'no-panel':''].join(' ')} ref={ref} style={{'--gw':dock+'px','--rail-width':railWidth+'px','--terminal-size':s.prefs[device].terminalSize+'px'}} onPointerDownCapture={e=>{setActive(device);if(toast&&!toast.action&&!e.target.closest('.toast'))setToast(null)}} onFocusCapture={()=>setActive(device)}>
 {phoneOffline&&<div className="offline-screen"><I n="offline" s={28}/><h2>Phone offline</h2><p>Reconnect to see updates or control a session. Your computers keep running.</p><button className="btn primary" onClick={()=>change(d=>{d.live.phone=true})}>Reconnect phone</button></div>}
 {!mobile&&(hiddenWindow?
 <div className="window-rest"><button className="btn outline" onClick={()=>setHiddenWindow(null)}><img src={art.icon} width="18" alt=""/>{hiddenWindow==='closed'?'Reopen Togle':'Restore Togle'}</button></div>:
 <WindowBar full={full} setFull={setFull} hide={state=>{setFull(false);setHiddenWindow(state)}}/>)}
 <div className="window-body" hidden={!!hiddenWindow}>
 <div className="work-row" inert={dialog||overlay||phoneOffline?true:undefined}>
 {!narrow&&!navHidden&&<Navigation/>}
 {railWidth>0&&railLimit>=sidebar.min&&<div className={'rail-divider'+(drag?.side==='rail'?' resizing':'')} role="separator" tabIndex={0}
  aria-label="Resize sidebar" aria-orientation="vertical" aria-valuemin={sidebar.icons} aria-valuemax={railLimit} aria-valuenow={railWidth}
  aria-valuetext={small?'Icons only':railWidth+' pixels'} title="Drag to resize sidebar · Double-click to reset"
  onPointerDown={e=>startDrag(e,'rail',railWidth)} onKeyDown={railKeys} onDoubleClick={()=>{setPanel(false);setRailSize(null)}}/>}
 <main className={'main page-'+v.page}><App/></main>
 </div>
 {narrow&&!navHidden&&!overlay&&!phoneOffline&&<div className="phone-strip" inert={dialog?true:undefined}><Navigation/></div>}
 {overlay&&<div className="panelveil" onClick={()=>setGeni(false)}/>}
 <div className={'dock '+(overlay?'overlay':'')} hidden={!geni||phoneOffline} inert={dialog?true:undefined}>
 {!overlay&&geni&&<div className={'sizer'+(drag?.side==='geni'?' resizing':'')} role="separator" aria-label="Resize Ask Geni" tabIndex={0} aria-orientation="vertical" aria-valuenow={dock} aria-valuemin={322} aria-valuemax={Math.min(width-752,565)} onPointerDown={e=>startDrag(e,'geni',dock)} onDoubleClick={()=>setGwidth(377)} onKeyDown={e=>{if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();setGwidth(Math.max(322,Math.min(width-752,565,dock+(e.key==='ArrowLeft'?16:-16))))}}}/>}
 <Geni/>
 </div>
 </div>
 {dialog&&!phoneOffline&&<Dialogs key={dialog.name}/>}
 {toast&&!phoneOffline&&!hiddenWindow&&<div className="toast" role="status"><I n="checkCircle" s={16}/><span>{toast.text}</span>{toast.action&&<button onClick={()=>{setToast(null);toast.action()}}>{toast.label}</button>}<button title="Dismiss" aria-label="Dismiss notification" onClick={()=>setToast(null)}><I n="smallX" s={16}/></button></div>}
 </section></Desk.Provider>
}

function Preview(){
 const [mode,setMode]=useState(modeStart), [key,setKey]=useState(0)
 const [layout,layoutTo]=useState(['both','two-devices'].includes(initial)?'both':initial==='phone'?'phone':['both','phone'].includes(query.get('view'))?query.get('view'):matchMedia('(max-width: 640px)').matches?'phone':'desk')
 const [active,setActive]=useState(layout==='phone'?'phone':'desk')
 const [pins,setPins]=useState(loadPins)
 useEffect(()=>savePreference('projects',pins),[pins])
 function sampleState(mode,preview){
  const state=seed(mode)
  if(preview==='live'&&layout!=='phone')startMeeting(state,agentView(state).events.find(e=>e.id==='standup'),'desk',Date.now()-24000)
  return state
 }
 const [sample,setS]=useState(()=>sampleState(modeStart,initial))
 const s=React.useMemo(()=>agentView(sample),[sample])
 const [theme,setTheme]=useState(query.get('theme')==='light'?'light':'dark')
 const [guide,setGuide]=useState(initial==='research'||initial==='guide')
 const [full,setFull]=useState(query.get('view')==='full')
 const [tour,setTour]=useState({step:entry,preview:initial})
 const [step,setStep]=useState(entry)
 const timers=useRef({})
 const change=useCallback(fn=>setS(old=>{const n=structuredClone(old);fn(n);return n}),[])
 const setLayout=view=>{layoutTo(view);setActive(view==='phone'?'phone':'desk');if(step==='phone'&&view==='desk')setStep('today')}
 function reset(scenario=mode,next=scenario==='setup'?'setup':scenario==='offline'?'agents':scenario==='daily'?'today':'inbox',preview){
  Object.values(timers.current).forEach(clearTimeout);timers.current={}
  setS(sampleState(scenario,preview));setMode(scenario);setStep(next);setTour({step:next,preview});setKey(k=>k+1)
 }
 const watch=s.release.watch
 const watching=watch&&releaseState(s,watch.device)?.watching
 useEffect(()=>{
  if(!watching)return
  const timer=setTimeout(()=>change(d=>{
   if(d.release.watch&&releaseState(d,d.release.watch.device)?.watching)finishRelease(d)
  }),6500)
  return()=>clearTimeout(timer)
 },[watching,watch?.version,key])
 const run=(id,text,answer,expectedGroup)=>{
  clearTimeout(timers.current[id])
  const job=uid()
  change(d=>{
   const t=d.tasks.find(t=>t.id===id);if(!t)return
   const log=t.log||[]
   const root=agentPane(taskGroup(d,t))
   if(!root||expectedGroup&&t.agent!==expectedGroup)return
   root.log=[...root.log.slice(-99),{cmd:text,lines:[],job}]
   updateTask(d,id,{log:[...log,{by:'me',text}],status:'working',choices:null,progress:'Checking the details…',job})
  })
  timers.current[id]=setTimeout(()=>change(d=>{
   const t=d.tasks.find(t=>t.id===id);if(t?.job!==job||t.status!=='working')return
   if(!d.live[t.host]){updateTask(d,id,{status:'waiting',job:null,progress:null});return}
   const body=answer||(id==='review'&&text==='Returning users'?'I’d lead with “Pick up where you left off” and show the last project.':id==='review'?'I’d lead with “Start your first project”. It gives new visitors a clear next step.':id==='export'?'I checked the three example exports again. All 18 tests passed. The patch is ready to inspect in Storefront.':'I added your request to the working notes for “'+t.title+'”. The draft is ready to review. Nothing was sent.')
   const echo=agentPane(taskGroup(d,t))?.log.find(line=>line.job===job)
   if(echo)echo.lines=[body]
   updateTask(d,id,{status:'ready',job:null,progress:null,log:[...t.log,{by:'agent',text:body}]})
  }),2600)
 }
 useEffect(()=>{
  const system=matchMedia('(prefers-color-scheme: dark)')
  const paint=()=>{document.documentElement.dataset.theme=theme==='system'?(system.matches?'dark':'light'):theme}
  paint();system.addEventListener('change',paint)
  return()=>system.removeEventListener('change',paint)
 },[theme])
 useEffect(()=>{
  const shortcuts=e=>{if(full&&e.key==='Escape'&&!document.querySelector('.modal,.geni-on,.focus-only'))setFull(false)}
  window.addEventListener('keydown',shortcuts)
  return()=>window.removeEventListener('keydown',shortcuts)
 },[full])
 function jump(where,view){
  const scenario=scenarios.some(([k])=>k===where)?where:null
  const next=scenario&&scenario!=='setup'?scenario==='offline'?'agents':'inbox':where
  setGuide(false)
  if(typeof view==='string')setLayout(view)
  else if(next==='phone')setLayout(matchMedia('(max-width: 700px)').matches?'phone':'both')
  else if(step==='phone'&&layout==='both')setLayout('desk')
  if(scenario||guide||mode==='setup'&&!Object.values(s.bindings).some(a=>Object.values(a).some(Boolean)))reset(scenario||'daily',next)
  else {setStep(next);setTour({step:next})}
 }
 function onPage(page){
  if(page==='today'&&tour.step==='phone'&&layout!=='desk'){setStep('phone');return}
  if(page==='agents'&&tour.step==='setup'&&mode==='setup'&&step==='setup')return
  setStep(page)
 }
 useEffect(()=>{
  const hash=guide?'research':step==='phone'&&layout==='both'?'both':(step==='inbox'&&['expired','missing'].includes(mode)||step==='agents'&&mode==='offline')?mode:slug(step)
  if(!guide&&['live','settings'].includes(tour.preview)&&location.hash==='#'+tour.preview&&step===tour.step)return
  if(location.hash!=='#'+hash)history.replaceState(null,'','#'+hash)
 },[step,guide,mode,layout,tour])
 useEffect(()=>{
  const openLink=()=>{
   const id=location.hash.slice(1).split(/[&/]/)[0].toLowerCase()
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
  if(mode==='setup'&&Object.values(s.bindings).some(b=>Object.values(b).some(Boolean)))setMode('daily')
 },[mode,s.bindings])
 return <div className={'preview '+layout+'-view '+(full&&!guide?'fullscreen':'')}>
 <PreviewBar {...{step,jump,layout,setLayout,mode,reset,theme,setTheme,guide,setGuide,setFull}}/>
 <div className="devices-preview" hidden={guide} inert={guide?true:undefined}>
 {['desk','phone'].map(device=><div key={device} className={'frame frame-'+device}>
 {device==='phone'&&<div className="phone-status"><b>9:15</b><span/><svg viewBox="0 0 54 14" width="54" height="14" aria-hidden="true"><path fill="currentColor" d="M1 12V9h2v3zm4 0V7h2v5zm4 0V5h2v7zm4 0V2h2v10zM18 5q7-6 14 0l-7 7zM36 4h13v6H36zM52 5h2v4h-2z"/><rect x="34.5" y="2.5" width="17" height="9" rx="2" stroke="currentColor" fill="none"/></svg></div>}
 <Workspace {...{s,change,pins,setPins,mode,device,run,theme,setTheme,setActive,tour,onPage,full,setFull}} active={!guide&&device===active} key={key} />
 </div>)}
 </div>
 <footer className="previewfoot" hidden={guide}><span>Togle Astra · Interactive prototype</span><span><span className="swipe">Swipe between devices · </span>Sample data · Nothing is sent or run</span><button onClick={()=>setGuide(true)}>Explore the research <I n="arrowNE" s={13}/></button></footer>
 {full&&!guide&&layout==='phone'&&<button className="show-preview" onClick={()=>setFull(false)} title="Show preview controls" aria-label="Show preview controls"><I n="chevron" s={14}/></button>}
 {guide&&<Guide close={()=>setGuide(false)} jump={jump}/>}
 </div>
}
createRoot(document.getElementById('app')).render(<Preview/>)
