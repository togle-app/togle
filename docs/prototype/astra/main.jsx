import React,{useEffect,useState,useRef,useCallback} from 'react'
import {createRoot} from 'react-dom/client'
import {agentView} from './mcp'
import {seed,pages,hosts,availableMail,isNew,uid,updateTask} from './model'
import {Desk,art,Btn,Seg,Choice,Orb,Avatar,I,Dot,keyName,useWidth} from './ui'
import {Inbox} from './inbox'
import {Meetings} from './meetings'
import {Agents} from './terminal'
import {Tasks} from './tasks'
import {Geni} from './geni'
import {Dialogs} from './dialogs'
import {Guide} from './guide'

const scenarios=[['daily','Daily workspace'],['setup','First setup'],['expired','Agent access expired'],['missing','Missing MCP tool'],['offline','TSOL offline']]
const query=new URLSearchParams(location.search)
const initial=location.hash.slice(1).split('/')[0].toLowerCase()
const entry=initial==='terminal'||initial==='offline'?'agents':['calendar','meeting-prep'].includes(initial)?'meetings':initial==='scheduled'?'tasks':pages.some(([key])=>key===initial)?initial:'inbox'
const modeStart=scenarios.some(([key])=>key===initial)?initial:'daily'
const navIds={tasks:'taskId',inbox:'mailId',meetings:'eventId',agents:'agentId'}
function Workspace({s,change,device,mode,start,run,showGuide,setActive,active,fullscreen,setFullscreen,theme,setTheme}){
 const mobile=device==='phone'
 const [ref,width]=useWidth(mobile?386:1366)
 const [v,setV]=useState({page:start,taskId:'export',agentId:mode==='offline'?'release':'store',mailId:'launch',eventId:'standup',detail:!mobile||['terminal','email','meeting-prep'].includes(initial),scope:'all',mailbox:'focus',host:'all',taskTab:initial==='scheduled'&&start==='tasks'?'scheduled':'all',day:0,calMode:'agenda',agentFilter:'all',rail:false,mailQuery:'',taskQuery:'',agentQuery:''})
 const [dialog,setDialog]=useState(null)
 const [geni,setGeni]=useState(initial==='geni')
 const [request,setRequest]=useState(null)
 const [gwidth,setGwidth]=useState(377)
 const [toast,setToast]=useState(null)
 const [panel,setPanel]=useState(true)
 const [focus,setFocus]=useState(false)
 const [drag,setDrag]=useState(null)
 const narrow=mobile||width<740
 const small=width<1070||focus||v.rail||geni&&width<1370
 const overlay=geni&&(narrow||width<1080)
 const dock=Math.min(gwidth,Math.max(322,width-752))
 const remain=width-(geni&&!overlay?dock:0)
 const navHidden=focus&&v.page==='agents'
 const navigate=useCallback(p=>setV(old=>({...old,...(typeof p==='function'?p(old):p)})),[])
 const show=useCallback((name,args={})=>setDialog({name,...args}),[])
 const close=useCallback(()=>setDialog(null),[])
 function go(page,id,extra={}){
  setDialog(null)
  if(overlay||narrow)setGeni(false)
  setFocus(false);setPanel(true)
  const arg=id?{[navIds[page]]:id}:{}
  if(id&&page==='inbox'){
   arg.scope='all';arg.mailbox=s.handled[id]?'handled':s.snoozed[id]?'later':'all';arg.mailQuery=''
   change(d=>{d.seen[id]=true})
  }
  if(id&&page==='tasks'){arg.host='all';arg.taskTab='all';arg.taskQuery=''}
  if(id&&page==='agents'){arg.host='all';arg.agentFilter='all';arg.agentQuery=''}
  if(id&&page==='meetings'){arg.scope='all';arg.day=s.events.find(e=>e.id===id)?.day??0;arg.calMode='agenda'}
  navigate({page,detail:!!id||!narrow,...arg,...extra})
 }
 function select(key,id){
  navigate({[key]:id,detail:true})
  if(key==='mailId')change(d=>{d.seen[id]=true})
 }
 function ask(text,options={}){
  setDialog(null);setGeni(true);setFocus(false)
  if(text)setRequest({id:uid(),text,...options})
 }
 function toggleGeni(){setGeni(g=>!g);setFocus(false)}
 const notify=useCallback((text,action,label='Undo')=>setToast({text,action,label}),[])
 useEffect(()=>{if(!toast)return;const t=setTimeout(()=>setToast(null),toast.action?5600:2900);return()=>clearTimeout(t)},[toast])
 useEffect(()=>{
  if(!active)return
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
   if(e.altKey&&'1234'.includes(e.key)){e.preventDefault();go(pages[+e.key-1][0])}
   else if(e.key==='/'&&!e.metaKey&&!e.ctrlKey){e.preventDefault();show('palette')}
  }
  window.addEventListener('keydown',handle)
  return()=>window.removeEventListener('keydown',handle)
 })
 useEffect(()=>{
  if(narrow&& !mobile&&!['terminal','email','meeting-prep'].includes(initial))navigate({detail:false})
  if(narrow&&mode==='setup'&&!mobile)setGeni(false)
 },[narrow])
 useEffect(()=>{
  if(!drag)return
  const move=e=>setGwidth(Math.max(322,Math.min(width-752,565,drag.w+drag.x-e.clientX)))
  const stop=()=>setDrag(null)
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',stop);window.addEventListener('pointercancel',stop)
  return()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',stop);window.removeEventListener('pointercancel',stop)}
 },[drag,width])
 const counts={inbox:availableMail(s).filter(m=>isNew(s,m)).length,tasks:s.tasks.filter(t=>t.status==='waiting'&&(!mobile||s.grants[t.host].tasks)).length}
 const ctx={s,v,change,navigate,go,select,show,close,dialog,geni,setGeni,ask,request,setRequest,notify,device,mobile,narrow,small,width,remain,run,showGuide,focus,setFocus,panel,setPanel,theme,setTheme}
 const App={inbox:Inbox,agents:Agents,meetings:Meetings,tasks:Tasks}[v.page]
 const nav=pages.map(([id,name,icon],i)=><button key={id} title={name+' · Alt+'+(i+1)} className={'navitem '+(id===v.page&&!(narrow&&geni)?'chosen':'')} aria-label={name} aria-current={id===v.page?'page':undefined} onClick={()=>go(id)}>
  <I n={icon} s={19}/><span>{name}</span>{!!counts[id]&&<b className={'count '+id}>{counts[id]}</b>}
 </button>)
 const hostList=['pc','vps','phone']
 return <Desk.Provider value={ctx}><section aria-label={mobile?'Paired phone':'Desktop workspace'} className={['workspace',device,narrow?'narrow':'',small?'slim':'',remain<925?'tight':'',geni?'geni-on':'',drag?'drag':'',navHidden?'focus-only':'',v.detail?'detail-on':'list-on',!panel?'no-panel':''].join(' ')} ref={ref} style={{'--gw':dock+'px'}} onPointerDownCapture={e=>{setActive(device);if(toast&&!toast.action&&!e.target.closest('.toast'))setToast(null)}} onFocusCapture={()=>setActive(device)}>
 <div className="work-row" inert={dialog||overlay?true:undefined}>
 {!narrow&&!navHidden&&<aside className="rail">
  <div className="brand row"><button className="brandname" title={small?'Expand navigation':'Collapse navigation'} aria-label="Toggle navigation" onClick={()=>navigate({rail:!v.rail})}><img src={art.icon} alt=""/><strong>Togle</strong></button><Btn icon="sidebar" size={17} label="Collapse navigation" kind="muted" onClick={()=>navigate({rail:true})}/></div>
  <button className={'open-geni '+(geni?'active':'')} title="Ask Geni · Alt+G" aria-label="Ask Geni" onClick={toggleGeni}><Orb s={24}/><span>Ask Geni</span><kbd>Alt G</kbd></button>
  <button className="navitem find" onClick={()=>show('palette')} title="Search and commands" aria-label="Search and commands"><I n="search" s={18}/><span>Search</span><kbd>{keyName} K</kbd></button>
  <nav>{nav}</nav>
  <div className="grow"/>
  <section className="devices"><button className="sectionCap" onClick={()=>show('settings',{tab:'devices'})}>Devices<I n="right" s={13}/></button>
   {hostList.map(h=><button className="navitem machine" onClick={()=>show('settings',{tab:'devices',host:h})} key={h} aria-label={hosts[h].name+' device settings'} title={hosts[h].name+' · '+(s.live[h]?'Connected':'Offline')}><I n={hosts[h].icon}/><span>{hosts[h].name}</span><Dot color={s.live[h]?'teal':'grey'}/></button>)}
  </section>
  <button className="persona" onClick={()=>show('settings')} aria-label="Settings and connections" title="Settings and connections"><Avatar who="alex" size={31}/><span>Alex Morgan<small>{Object.values(s.access).filter(x=>x.mail||x.cal).length||'No'} {Object.values(s.access).filter(x=>x.mail||x.cal).length===1?'account':'accounts'}</small></span><I n="settings" s={17}/></button>
 </aside>}
 <main className={'main page-'+v.page}><App/></main>
 </div>
 {narrow&&!navHidden&&!overlay&&<nav className="phone-nav" inert={dialog?true:undefined}>{nav}<button className="navitem ask-phone" onClick={toggleGeni}><Orb s={23}/><span>Ask Geni</span></button></nav>}
 {overlay&&<div className="panelveil" onClick={()=>setGeni(false)}/>}
 <div className={'dock '+(overlay?'overlay':'')} hidden={!geni} inert={dialog?true:undefined}>
 {!overlay&&geni&&<div className="sizer" role="separator" aria-label="Resize Ask Geni" tabIndex={0} aria-orientation="vertical" aria-valuenow={dock} aria-valuemin={322} aria-valuemax={Math.min(width-752,565)} onPointerDown={e=>{e.preventDefault();setDrag({w:dock,x:e.clientX})}} onDoubleClick={()=>setGwidth(377)} onKeyDown={e=>{if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();setGwidth(Math.max(322,Math.min(width-752,565,dock+(e.key==='ArrowLeft'?16:-16))))}}}/>}
 <Geni/>
 </div>
 {dialog&&<Dialogs key={dialog.name}/>}
 {toast&&<div className="toast" role="status"><I n="checkCircle" s={16}/><span>{toast.text}</span>{toast.action&&<button onClick={()=>{setToast(null);toast.action()}}>{toast.label}</button>}<button title="Dismiss" aria-label="Dismiss notification" onClick={()=>setToast(null)}><I n="smallX" s={16}/></button></div>}
 </section></Desk.Provider>
}

function Preview(){
 const [mode,setMode]=useState(modeStart), [key,setKey]=useState(0)
 const [layout,setLayout]=useState(initial==='two-devices'?'both':['both','phone'].includes(initial)?initial:['both','phone'].includes(query.get('view'))?query.get('view'):'desk')
 const [active,setActive]=useState(layout==='phone'?'phone':'desk')
 const [sample,setS]=useState(()=>seed(modeStart))
 const s=React.useMemo(()=>agentView(sample),[sample])
 const [theme,setTheme]=useState(query.get('theme')==='light'?'light':'dark')
 const [guide,setGuide]=useState(initial==='research'||initial==='guide')
 const [full,setFull]=useState(query.get('view')==='full')
 const [start,setStart]=useState(entry)
 const timers=useRef({})
 const change=useCallback(fn=>setS(old=>{const n=structuredClone(old);fn(n);return n}),[])
 const reset=(scenario=mode,page=scenario==='offline'?'agents':'inbox')=>{
  Object.values(timers.current).forEach(clearTimeout);timers.current={}
  setS(seed(scenario));setMode(scenario);setStart(page);setKey(k=>k+1)
 }
 const run=(id,text,answer)=>{
  clearTimeout(timers.current[id])
  const job=uid()
  change(d=>{
   const t=d.tasks.find(t=>t.id===id);if(!t)return
   const log=t.log||[]
   const root=d.sessions.find(a=>a.id===t.agent)?.tabs[0]
   if(root)root.log=[...root.log.slice(-99),{cmd:text,lines:[],job}]
   updateTask(d,id,{log:[...log,{by:'me',text}],status:'working',choices:null,progress:'Checking the details…',job})
  })
  timers.current[id]=setTimeout(()=>change(d=>{
   const t=d.tasks.find(t=>t.id===id);if(t?.job!==job||t.status!=='working')return
   if(!d.live[t.host]){updateTask(d,id,{status:'waiting',job:null,progress:null});return}
   const body=answer||(id==='review'?'I’d lead with “Start your first project”. It gives new visitors a clear next step.':id==='export'?'I checked the three example exports again. All 18 tests passed. The patch is ready to inspect in Storefront.':'I added your request to the working notes for “'+t.title+'”. The draft is ready to review. Nothing was sent.')
   const echo=d.sessions.find(a=>a.id===t.agent)?.tabs[0].log.find(line=>line.job===job)
   if(echo)echo.lines=[body]
   updateTask(d,id,{status:'ready',job:null,progress:null,log:[...t.log,{by:'agent',text:body}]})
  }),2600)
 }
 useEffect(()=>{document.documentElement.dataset.theme=theme},[theme])
 useEffect(()=>{
  const shortcuts=e=>{if(full&&e.key==='Escape'&&!document.querySelector('.modal,.geni-on,.focus-only'))setFull(false)}
  window.addEventListener('keydown',shortcuts)
  return()=>window.removeEventListener('keydown',shortcuts)
 },[full])
 function jump(where,view){
  setGuide(false)
  if(view){setLayout(view);setActive(view==='phone'?'phone':'desk')}
  reset(scenarios.some(([k])=>k===where)?where:'daily',pages.some(([p])=>p===where)?where:where==='offline'?'agents':'inbox')
 }
 return <div className={'preview '+layout+'-view '+(full?'fullscreen':'')}>
 <header className="previewbar" inert={guide?true:undefined}>
  <div className="signature"><span className="astraGlyph" aria-hidden="true"><svg width="23" height="23" viewBox="0 0 24 24"><path fill="currentColor" d="M12 0Q12.8 11.1 24 12Q12.8 12.9 12 24Q11.2 12.9 0 12Q11.2 11.1 12 0Z"/><circle cx="19.5" cy="4.5" r="1.5" fill="currentColor"/></svg></span>Astra<span className="previewlabel">Design preview</span></div>
  <Seg options={[['desk','Desktop','monitor'],['both','Both','both'],['phone','Phone','phone']]} value={layout} label="Preview device" set={n=>{setLayout(n);setActive(n==='phone'?'phone':'desk')}}/>
  <div className="previewtools row">
   <Choice options={scenarios} value={mode} set={val=>reset(val)} label="Preview scenario" small/>
   <Btn label="Reset prototype" icon="retry" onClick={()=>reset()}/>
   <Btn icon={theme==='dark'?'sun':'moon'} label={theme==='dark'?'Light theme':'Dark theme'} onClick={()=>setTheme(t=>t==='dark'?'light':'dark')}/>
   <Btn kind="guidebtn" icon="book" label="Design notes and research" onClick={()=>setGuide(true)}><span>Design notes</span></Btn>
   <Btn icon="expand" label="Hide preview controls" onClick={()=>setFull(true)}/>
  </div>
 </header>
 <div className="devices-preview" inert={guide?true:undefined}>
 {['desk','phone'].map(device=><div key={device} className={'frame frame-'+device}>
 {device==='phone'&&<div className="phone-status"><b>9:15</b><span/><svg viewBox="0 0 54 14" width="54" height="14" aria-hidden="true"><path fill="currentColor" d="M1 12V9h2v3zm4 0V7h2v5zm4 0V5h2v7zm4 0V2h2v10zM18 5q7-6 14 0l-7 7zM36 4h13v6H36zM52 5h2v4h-2z"/><rect x="34.5" y="2.5" width="17" height="9" rx="2" stroke="currentColor" fill="none"/></svg></div>}
 <Workspace {...{s,change,mode,device,run,theme,setTheme,setActive,start}} active={device===active} showGuide={()=>setGuide(true)} key={key} />
 </div>)}
 </div>
 <footer className="previewfoot"><span>Interactive prototype</span><span><span className="swipe">Swipe between devices · </span>Sample data · Nothing is sent or run</span><button onClick={()=>setGuide(true)}>Explore the flows <I n="arrowNE" s={13}/></button></footer>
 {full&&<button className="show-preview" onClick={()=>setFull(false)} title="Show preview controls" aria-label="Show preview controls"><I n="chevron" s={14}/></button>}
 {guide&&<Guide sectionStart={initial==='research'?'research':'try'} close={()=>setGuide(false)} jump={jump}/>}
 </div>
}
createRoot(document.getElementById('app')).render(<Preview/>)
