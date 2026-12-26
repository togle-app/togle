import React,{useRef,useState,useEffect,useLayoutEffect} from 'react'
import {accounts,uid,isAI,agentPane,canWrite,newPane,tabName,prepareOutput,taskGroup} from './model'
import {Desk,useDesk,MobileActions,ToolMark,Btn,Empty,Top,Status,Host,Dot,Orb,I,Seg} from './ui'
import {finishRelease,releaseState} from './attention'
import {Explorer} from './explorer'
import {fullPath} from './projects'
import {Devices} from './tasks'
import {TeamView} from './coordinator'
import {commandOffer,coordinatorTitle,linkedAgents,sessionStatus,sessionVisible,sessionView,updateSessionView} from './coordination.js'
import {SessionPermissionSwitch} from './session-permission.jsx'
import {supportsSessionPermission} from './session-permission.js'

export function Agents(){
 const {s,v,device,show,go,navigate}=useDesk()
 const all=s.sessions.filter(x=>sessionVisible(s,device,x)&&(v.host==='all'||v.host===x.host))
 const status=x=>sessionStatus(s,device,x)
 const rows=all.filter(x=>{
  const state=status(x)
  const match=v.agentFilter==='all'||v.agentFilter===state||v.agentFilter==='waiting'&&state==='paused'
  return match&&[coordinatorTitle(x),x.title,x.geni?'Geni':'',x.project,...x.tabs.map(t=>t.type),s.devices[x.host].name].join(' ').toLowerCase().includes(v.agentQuery.trim().toLowerCase())
 })
 // Filters affect the browser. Selecting any row opens that project session.
 const current=all.find(x=>x.id===v.agentId)||all[0]
 React.useEffect(()=>{if(v.agentId!==current?.id)navigate({agentId:current?.id,paneId:v.lastPane?.[current?.id]})},[current?.id,v.agentId])
 const launch=()=>show('newSession',{host:v.host==='all'?'pc':v.host})
 return <>
 <section className="listcol agentcol">
 <header className="listhead">
 <div className="row"><h1 className="grow">Sessions</h1><Btn label="Agent profiles" icon="bot" onClick={()=>show('settings',{tab:'profiles'})}/><Btn label="Manage devices" icon="both" onClick={()=>go('devices')}/><MobileActions/></div>
 <div className="row"><Devices/></div>
 <button className="add-task" onClick={launch}><I n="plus"/>New session</button>
 <label className="inline-search"><I n="search"/><input value={v.agentQuery} aria-label="Search sessions" placeholder="Search projects or sessions" onChange={e=>navigate({agentQuery:e.target.value})}/>{v.agentQuery&&<button aria-label="Clear search" onClick={()=>navigate({agentQuery:''})}><I n="smallX"/></button>}</label>
 <div className="tabs">{[['all','All'],['working','Working'],['waiting','Waiting'],['ready','Review']].map(([key,label])=><button key={key} className={v.agentFilter===key?'active':''} onClick={()=>navigate({agentFilter:key})}>{label}</button>)}</div></header>
 <div className="grow scroller">
 <Explorer rows={rows}/>
 {!rows.length&&<Empty title="No matching sessions" icon="terminal" text="Try a different filter or start a session."><Btn kind="text" onClick={()=>navigate({agentFilter:'all',agentQuery:'',host:'all'})}>Clear session filters</Btn></Empty>}
 </div>
 <div className="listfoot"><button className="row" onClick={()=>show('usage')}><I n="usage"/>Agent usage <span className="grow"/><I n="right" s={14}/></button></div>
 </section>
 <section className="detail terminal-detail">{current?<WorkspaceSession key={current.id} x={current} status={status(current)}/>:<><Top><span className="grow">Sessions</span></Top><Empty icon="terminal" title="Open a terminal" text="Choose an agent or start with a plain shell."/></>}</section>
 </>
}

// The right panel keeps its own CLI tab, recipient and linked terminal.
export function SessionDetail({x,back,backLabel}){
 const desk=useDesk()
 const v=sessionView(desk.v,x.id)
 const navigate=patch=>desk.navigate(old=>updateSessionView(old,x.id,patch))
 const member=v.memberId&&linkedAgents(desk.s,desk.device,x).find(item=>item.id===v.memberId)
 const returnToChat=()=>navigate({memberId:null})
 useEffect(()=>{if(v.memberId&&!member)returnToChat()},[v.memberId,member])
 return <Desk.Provider value={{...desk,v,navigate,narrow:true,focus:false}}>
  <section className="detail terminal-detail session-detail" aria-label={member?.title||coordinatorTitle(x)}>
   <GeniSession x={x} hidden={!!member} back={<Btn autoFocus icon="back" label={backLabel} onClick={back}/>}/>
   {member&&<LinkedTerminal key={member.id} x={member} lead={x} onBack={returnToChat}/>}
  </section>
 </Desk.Provider>
}

function LinkedTerminal({x,lead,onBack,workspace=false}){
 const desk=useDesk()
 const [v,setView]=useState(()=>({page:'agents',agentId:x.id,detail:true,paneId:agentPane(x)?.id}))
 const navigate=patch=>setView(old=>({...old,...(typeof patch==='function'?patch(old):patch)}))
 const back=<div className="return-lead row"><button autoFocus className="grow" onClick={onBack}><I n="left" s={15}/><span className="ellipsis">Back to {coordinatorTitle(lead)}</span></button>
  {!workspace&&<Btn icon="smallX" label="Close Ask Geni" onClick={()=>desk.setGeni(false)}/>}</div>
 return <Desk.Provider value={{...desk,v,navigate}}>
  <Terminal x={x} status={sessionStatus(desk.s,desk.device,x)} back={back}/>
 </Desk.Provider>
}
function SessionTaskActions({x,task}){
 const {s,device,show,go}=useDesk()
 const writer=canWrite(s,x.host,device)
 if(!task)return (writer||x.geni)?<Btn kind="outline" icon="link" label="Link task" disabled={!writer} onClick={()=>show('linkTask',{groupId:x.id})}><span className={x.geni?'task-label':'link-text'}>Link task</span></Btn>:null
 return <div className="row task-link">
  <Btn kind="soft" icon="tasks" label="Open task" onClick={()=>go('tasks',task.id)}><span className={x.geni?'task-label':'optional'}>Open task</span></Btn>
  {writer&&<Btn kind="soft" icon="chevron" size={14} label="Manage task link" onClick={()=>show('unlinkTask',{groupId:x.id,taskId:task.id})}/>}
 </div>
}

const childCount=count=>!count?'View children':count===1?'1 linked session':count+' linked sessions'
function SessionSwitch({chat,set}){
 return <Seg label="Geni session view" className="co-switch" options={[['chat','Chat','geniSpark'],['terminal','Terminal','terminal']]} value={chat?'chat':'terminal'} set={set}/>
}

function GeniSession({x,back,hidden}){
 const {s,device,v,navigate,show,setGeni}=useDesk()
 const [open,setOpen]=useState(false)
 const terminal=!!v.terminalOnly
 const count=linkedAgents(s,device,x).length
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 function switchView(view){
  setOpen(false)
  const terminalOnly=view==='terminal'
  if(terminalOnly!==terminal)navigate({terminalOnly})
 }
 function closeList(e){
  if(e.key!=='Escape'||!open)return
  e.stopPropagation()
  setOpen(false)
  e.currentTarget.querySelector('.co-mini')?.focus({preventScroll:true})
 }
 return <section className="co-page grow" hidden={hidden} onKeyDown={closeList}>
  <Top className="co-bar" detail={false}>
   {back}
   <Orb s={26}/><div className="grow co-name">
    <strong className="ellipsis">{coordinatorTitle(x)}</strong>
    <small className="ellipsis">Geni session · {s.devices[x.host].name} · {accounts[x.account].name}</small>
    <button className="co-mini" onClick={()=>setOpen(!open)} aria-expanded={open}>{childCount(count)}<I n={open?'up':'chevron'} s={13}/></button>
   </div>
   <div className="row co-controls">
    <SessionSwitch chat={!terminal} set={switchView}/>
    <SessionTaskActions x={x} task={task}/>
   </div>
   <Btn icon="sliders" kind="quiet" label="Manage Geni session" onClick={()=>show('teamEditor',{groupId:x.id})}/>
   <Btn icon="smallX" label="Close Ask Geni" onClick={()=>setGeni(false)}/>
  </Top>
  <TeamView lead={x} open={open}>
   {terminal&&<Terminal x={x} status={sessionStatus(s,device,x)}/>}
  </TeamView>
 </section>
}

// A Geni role adds coordination to the same session and terminal. An explicit
// Open Geni from a task can still inspect it alongside the user's work.
function WorkspaceSession({x,status}){
 const desk=useDesk()
 const {s,v,device,navigate,focus}=desk
 const view=sessionView(v,x.id)
 const chat=!!(x.geni&&view.workspaceChat&&!focus)
 const [links,setLinks]=useState(false)
 const [memberId,setMember]=useState(null)
 const member=x.geni&&memberId&&linkedAgents(s,device,x).find(y=>y.id===memberId)
 const update=patch=>navigate(old=>updateSessionView(old,x.id,patch))
 function switchView(mode){
  setLinks(false)
  setMember(null)
  update({workspaceChat:mode==='chat'})
 }
 function navigateTeam(patch){
  if(patch.memberId)return setMember(patch.memberId)
  if(patch.terminalOnly)return switchView('terminal')
  update(patch)
 }
 function escape(e){
  if(e.key!=='Escape'||focus||!member&&!links)return
  e.stopPropagation()
  if(member)setMember(null)
  else setLinks(false)
 }
 const count=x.geni?linkedAgents(s,device,x).length:0
 const controls=x.geni&&<div className="row workspace-co-actions" onKeyDown={escape}>
  <SessionSwitch chat={chat} set={switchView}/>
  <Btn kind={links?'soft':'quiet'} icon="branch" aria-expanded={links} onClick={()=>setLinks(open=>!open)}>
   {childCount(count)}
  </Btn>
 </div>
 if(member)return <div className="workspace-member grow" onKeyDown={escape}>
  <LinkedTerminal workspace x={member} lead={x} onBack={()=>setMember(null)}/>
 </div>
 return <>
  <SessionHeader x={x} status={status} controls={controls}/>
  {x.geni?<Desk.Provider value={{...desk,v:view,navigate:navigateTeam}}>
   <section className="co-page workspace-team grow" aria-label={coordinatorTitle(x)} onKeyDown={escape}>
    <TeamView lead={x} open={links&&!focus} inWorkspace>
     {/* Tabs, split panes and terminal input belong to the workspace. */}
     {!chat&&<Desk.Provider value={desk}><Terminal x={x} status={status} workspace/></Desk.Provider>}
    </TeamView>
   </section>
  </Desk.Provider>:<Terminal x={x} status={status} workspace/>}
 </>
}

function SessionHeader({x,status,back,controls}){
 const {s,device,show,narrow,focus,setFocus,panel,setPanel}=useDesk()
 const agent=agentPane(x)
 const editRole=()=>show('teamEditor',{groupId:x.id,inWorkspace:!back})
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 return <Top className={'sessiontop'+(controls?' workspace-co-header':'')} detail={!back}>
  {!back&&!narrow&&!focus&&<Btn icon="sidebar" label={panel?'Hide session list':'Show session list'} onClick={()=>setPanel(!panel)}/>}
  <div className="grow headtitle"><strong className="ellipsis">{coordinatorTitle(x)}</strong>
   <div className="meta">{x.geni&&<span className="geni-tag">Geni</span>}<Host id={x.host}/><span>·</span>{accounts[x.account].name}{agent&&!narrow&&<span className="ellipsis agent-profile">· {s.profiles.find(p=>p.id===agent.profile)?.label||agent.profile}</span>}</div>
  </div>
  {!focus&&<>
   {!narrow&&task&&<span className="sessioninfo row"><Status value={status}/></span>}
   {narrow&&!back&&<MobileActions/>}
   {controls}
   {x.geni?<Btn icon="sliders" label="Manage Geni session" onClick={editRole}/>:
    agent&&<Btn icon="geniSpark" kind="soft" label="Make Geni session" disabled={!canWrite(s,x.host,device)} onClick={editRole}><span className="optional">Make Geni</span></Btn>}
   <SessionTaskActions x={x} task={task}/>
  </>}
  {!back&&<Btn icon={focus?'shrink':'expand'} label={focus?'Leave focus mode':'Focus terminal'} onClick={()=>setFocus(!focus)}/>}
 </Top>
}

function Terminal({x,status,back,workspace=false}){
 const {s,v,device,change,show,go,narrow,navigate,remain,focus,setFocus,notify}=useDesk()
 const tab=v.paneId||x.tabs[0].id
 const setTab=paneId=>navigate(old=>({paneId,focusPrompt:x.id,lastPane:{...old.lastPane,[x.id]:paneId}}))
 const [find,setFind]=useState(false),[term,setTerm]=useState('')
 const [splitPct,resize]=useState(51)
 const wrap=useRef(null)
 const selected=x.tabs.find(t=>t.id===tab)||x.tabs[0]
 const tabBar=useRef()
 useLayoutEffect(()=>{
  const el=tabBar.current?.querySelector('.active')
  if(el&&tabBar.current.offsetWidth)el.scrollIntoView({block:'nearest',inline:'nearest'})
 },[selected.id])
 const online=s.live[x.host]&&(device!=='phone'||s.live.phone)
 const writer=canWrite(s,x.host,device)
 const agent=agentPane(x)
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const question=task?.status==='waiting'&&task.choices?.length>0
 const stopped=task?.id==='api'&&!!s.release.stopped
 const pending=task?.commandReview?.state==='pending'
 const offer=pending&&commandOffer(s,device,task.id)
 const locked=question||stopped||pending
 const canSplit=!narrow&&remain>720
 // Shells belong to the host. Split direction and the second pane belong
 // to the viewer, so opening a phone tab cannot collapse a desktop split.
 const layout=v.terminalLayouts?.[x.id]||x
 const setLayout=next=>navigate(old=>({terminalLayouts:{...old.terminalLayouts,[x.id]:next}}))
 const split=canSplit&&x.tabs.length>1?layout.split:false
 const side=selected!==x.tabs[0]?selected:x.tabs.find((t,i)=>i&&t.id===layout.side)||x.tabs.at(-1)
 const shown=split?[x.tabs[0],side]:[selected]
 const patch=fn=>change(d=>{
  const session=d.sessions.find(y=>y.id===x.id)
  if(sessionVisible(d,device,session)&&session.host===x.host&&session.account===x.account&&session.project===x.project&&canWrite(d,session.host,device))fn(session)
 })
 const host=s.devices[x.host]
 function add(split=false){
  if(!writer)return
  const id=uid()
  patch(session=>session.tabs.push(newPane(id,host.shell,x.project)))
  setLayout({split,side:id})
  setTab(id)
 }
 function choose(id){setTab(id);if(id!==x.tabs[0].id&&split)setLayout({split,side:id})}
 function remove(id){
  if(id===x.tabs[0].id||isAI(x.tabs.find(t=>t.id===id)?.type)||!writer)return
  patch(session=>{session.tabs=session.tabs.filter(t=>t.id!==id)})
  if(x.tabs.length===2)setLayout({split:false})
  if(id===tab)setTab(x.tabs[0].id)
 }
 function toggleSplit(dir){
  if(!writer||!canSplit)return
  if(x.tabs.length===1)add(dir)
  else setLayout({split:split===dir?false:dir,side:side.id})
 }
 function startResize(e){
  e.preventDefault();const rect=wrap.current.getBoundingClientRect()
  const move=ev=>resize(Math.max(24,Math.min(76,(split==='down'?(ev.clientY-rect.top)/rect.height:(ev.clientX-rect.left)/rect.width)*100)))
  const finish=()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',finish)}
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',finish)
 }
 useEffect(()=>{
  function handle(e){
   // A worker can be open both in the workspace and beside its coordinator.
   if(!wrap.current?.offsetWidth||!wrap.current.closest('.terminal-detail').contains(document.activeElement))return
   if(!(e.ctrlKey||e.metaKey)||!e.shiftKey)return
   const k=e.key.toLowerCase()
   if(['d','e','f','t','m'].includes(k)){
    e.preventDefault()
    if(k==='d')toggleSplit('right')
    if(k==='e')toggleSplit('down')
    if(k==='t')add()
    if(k==='f')setFind(x=>!x)
    if(k==='m'&&workspace)setFocus(!focus)
   }
  }
  window.addEventListener('keydown',handle)
  return()=>window.removeEventListener('keydown',handle)
 })
 function askMaster(){
  change(d=>prepareOutput(d,x.id,selected.id,device))
  setTab(x.tabs[0].id)
  notify('Output added to your draft. Review it before sending.')
 }
 return <>
 {back&&<SessionHeader x={x} status={status} back/>}
 {back}
 {!writer&&<div className="terminal-alert row"><I n={!online?'offline':'lock'}/><div className="grow">{!online?'Offline · Last screen only.':'Read only · Terminal input is off.'}</div><Btn kind="text" onClick={()=>show('settings',{tab:'devices',host:x.host})}>Devices</Btn></div>}
 {writer&&question&&shown.includes(agent)&&<div role="status" className="terminal-alert row"><div className="grow">The agent needs an answer before it can continue.</div><Btn kind="text" onClick={()=>go('tasks',task.id)}>Open question</Btn></div>}
 {writer&&stopped&&shown.includes(agent)&&<div role="status" className="terminal-alert row"><div className="grow">Resume staging from the original task before sending another request.</div><Btn kind="text" onClick={()=>go('tasks',task.id)}>Review checks</Btn></div>}
 {online&&pending&&<div role="status" className="terminal-alert row">
  <I n="shield"/><div className="grow">{offer?'The agent needs permission for one command.':writer?'Review this request directly on '+host.name+'.':'A command decision is pending on '+host.name+'.'}</div>
  {offer&&<Btn kind="soft" onClick={()=>show('commandReview',{offer})}>Review command</Btn>}
 </div>}
 <div className="terminaltool row">
 <div ref={tabBar} className="termtabs grow">{x.tabs.map((t,i)=><div key={t.id} className={'termtab row '+(selected.id===t.id?'active':'')}><button aria-pressed={selected.id===t.id} title={t.profile||fullPath(x.host,t.cwd)} onClick={()=>choose(t.id)}><ToolMark name={t.type} s={14}/>{tabName(x,t)}</button>{i>0&&!isAI(t.type)&&writer&&<button aria-label={'Close shell '+i} onClick={()=>remove(t.id)}><I n="smallX" s={13}/></button>}</div>)}</div>
 <Btn icon="plus" label="New shell tab" onClick={()=>add()} disabled={!writer}/>
 {canSplit&&<><Btn icon="split" label="Split right" kind={split==='right'?'soft':''} onClick={()=>toggleSplit('right')} disabled={!writer}/><Btn icon="splitDown" label="Split down" kind={split==='down'?'soft':''} onClick={()=>toggleSplit('down')} disabled={!writer}/></>}
 <Btn icon="search" label="Find in terminal" onClick={()=>{setFind(!find);setTerm('')}}/>
 </div>
 {find&&<div className="findterm row"><I n="search"/><input autoFocus placeholder="Find text on screen" value={term} aria-label="Find text on screen" onChange={e=>setTerm(e.target.value)} onKeyDown={e=>{if(e.key==='Escape'){e.stopPropagation();setTerm('');setFind(false)}}}/><Btn icon="smallX" label="Close terminal search" onClick={()=>{setFind(false);setTerm('')}}/></div>}
 <div ref={wrap} className={'terminalwrap grow '+(split||'single')} style={{'--ratio':splitPct+'%'}}>{shown.map((t,i)=><React.Fragment key={t.id}>
 {i===1&&<div className="termdrag" role="separator" tabIndex={0} aria-label="Resize terminal panes" onPointerDown={startResize} onDoubleClick={()=>resize(50)} onKeyDown={e=>{if(e.key.startsWith('Arrow'))resize(Math.max(24,Math.min(76,splitPct+(['ArrowRight','ArrowDown'].includes(e.key)?4:-4))))}}/>}
 <Pane x={x} pane={t} active={t.id===selected.id} activate={()=>choose(t.id)} write={writer&&!(locked&&t===agent)} patch={patch} term={term} split={!!split}/>
 </React.Fragment>)}</div>
 <div className="termfoot row"><Dot color={online?'teal':'grey'}/><span>{online?'Connected':'Offline'}</span>{selected===agent&&supportsSessionPermission(x)&&<SessionPermissionSwitch x={x}/>}<span className="optional inline"><I n="branch" s={13}/>build</span><span className="grow"/>{task?.id==='api'&&s.drafts.ship?.trim()&&s.inbox.some(m=>m.id==='ship')?<button className="return-reply" onClick={()=>show('send',{mailId:'ship',account:'work',text:s.drafts.ship})}><I n="mail" s={14}/>Review reply</button>:agent&&writer&&!locked&&!isAI(selected.type)&&selected.log.length>0?<button className="ask-master" title="Add the last command and its output to this agent’s draft" onClick={askMaster}><ToolMark name={x.tool} s={14}/>Ask {x.tool}</button>:<span className="term-simulation">Simulated terminal</span>}<button onClick={()=>show('commands')} aria-label="Terminal shortcuts"><I n="keyboard"/></button></div>
 </>
}
function example(x,p,s){
 const home=fullPath(x.host,p.cwd)
 const path=x.host==='pc'?'PS '+home+'> ':'alex@'+s.devices[x.host].name+' '+home+' $ '
 if(!isAI(p.type))return [['tone','Togle Shell  /  '+s.devices[x.host].shell],['subtle',s.devices[x.host].os+' · '+s.devices[x.host].name],['subtle',home],['',''],['subtle','Try pwd, ls, git status, or cargo test.']]
 const profile=s.profiles.find(row=>row.id===p.profile)
 const out=[['subtle',path+(profile?.command||p.type.toLowerCase().split(' ')[0])],['',''],['tone','  ✦  '+p.type+'  ·  '+accounts[x.account].name],['subtle','     '+home],['','']]
 if(x.id==='store')return [...out,['prompt-line','› Fix dates in CSV exports'],['',''],['','• I found the conversion in export.ts. The exporter used UTC before choosing a date.'],['',''],['accent-line','  Edited src/reports/export.ts'],['minus-line','  − const day = date.toISOString().slice(0, 10)'],['plus-line','  + const day = localDate(date, report.timeZone)'],['',''],['','• Checked the date in each report’s time zone.'],['subtle','  $ pnpm test export   · local · 3bf18a2'],['',''],['ok-line','  ✓  Tokyo        00:15 JST'],['ok-line','  ✓  Berlin       01:30 CEST'],['ok-line','  ✓  New York     23:45 EDT'],['',''],['ok-line','  18 passed  ·  0 failed  ·  0.84s'],['',''],['','The patch is ready for review. Changes are local.']]
 if(x.id==='release')return [...out,['prompt-line','› Draft customer release notes'],['',''],['','• Reading the changes since the last release…'],['subtle','  $ git log --oneline -8']]
 if(x.id==='api')return [...out,['prompt-line','› Verify the Friday release'],['',''],['ok-line','GET  /health   200   18ms'],['ok-line','GET  /export   200   47ms'],['subtle','  $ pnpm test release   · staging · '+s.release.revision],[s.release.passed===s.release.total?'ok-line':'accent-line','  '+s.release.passed+' of '+s.release.total+' checks passed'],['',s.release.failed?'✗ New York CSV export failed on staging.':s.release.passed===s.release.total?'✓ CSV export verified. Ready for review.':s.release.stopped?'Staging checks stopped. Resume checks from the task.':'Checking the final export…']]
 if(x.id==='web')return [...out,['prompt-line','› Suggest a welcome headline'],['',''],['','Should I focus on first-time visitors or people coming back to the app?']]
 return [...out,['','Ready for your instructions.'],['subtle','Type help to see the sample commands.']]
}
function respond(s,x,p,cmd){
 const k=cmd.trim().toLowerCase()
 if(k==='help'||k==='/help')return ['Available in this preview','  pwd   ls   cd <folder>   whoami   hostname','  git status    git branch    git diff','  cargo test    pnpm test     npm run dev    clear']
 if(k==='pwd')return [fullPath(x.host,p.cwd)]
 if(k==='hostname')return [s.devices[x.host].name]
 if(k==='whoami')return ['alex']
 if(/^ls\b|^dir$/.test(k))return ['src/    tests/    docs/    README.md    Cargo.toml']
 if(k==='git branch')return ['* build']
 if(k==='git status')return ['On branch build','Changes ready for review','  modified   src/reports/export.ts','  modified   tests/export.test.ts']
 if(k==='git diff')return ['diff --git a/src/reports/export.ts b/src/reports/export.ts','- const day = date.toISOString().slice(0, 10)','+ const day = localDate(date, report.timeZone)']
 if(/^(cargo|npm|pnpm|yarn) test\b/.test(k))return ['Running tests…','✓ 18 passed   0 failed   0.84s']
 if(k.startsWith('cd ')&&/^cd [\w.-]+$/.test(k))return []
 if(k.startsWith('echo '))return [cmd.slice(5)]
 return isAI(p.type)?['Sample request received in '+x.title+'. No agent was contacted.','Type help for interactive commands.']:['This command is outside the preview. Try help.']
}
function Pane({x,pane,write,active,activate,patch,term,split}){
 const {s,v,change,device,run,ask,navigate,notify}=useDesk()
 const busyPorts=s.sessions.filter(o=>o.host===x.host).flatMap(o=>o.tabs.map(t=>t.port)).filter(Boolean)
 const occupied=pane.log.at(-1)?.occupied
 let unused=3000
 while(busyPorts.includes(unused))unused++
 const node=useRef(),box=useRef(),[pos,setPos]=useState(-1),unsent=useRef('')
 const key=[device,x.id,pane.id].join(':')
 const text=s.drafts[key]||''
 useEffect(()=>{
  if(v.focusPrompt===x.id&&write&&active&&box.current?.offsetWidth){box.current.focus({preventScroll:true});navigate({focusPrompt:null})}
 },[v.focusPrompt,x.id,write,active])
 function setText(value){change(d=>{d.drafts[key]=value})}
 const lines=pane.clear?[]:example(x,pane,s)
 for(const log of pane.log){
  const receipt={queued:'Queued',unconfirmed:'Delivery unconfirmed',received:'Received'}[log.receipt]
  lines.push([receipt&&log.receipt!=='received'?'accent-line':'prompt-line',(receipt?receipt+' · ':'› ')+log.cmd],
   ...log.lines.map(t=>[t.startsWith('✓')||t.startsWith('+')?'ok-line':t.startsWith('-')?'red':'',t]))
 }
 useLayoutEffect(()=>{if(node.current)node.current.scrollTop=node.current.scrollHeight},[pane.log.length,pane.log.at(-1)?.lines.length,pane.clear,write,split])
 useLayoutEffect(()=>{if(term)node.current.querySelector('mark')?.scrollIntoView({block:'nearest'})},[term])
 useEffect(()=>{if(write&&active&&box.current?.offsetWidth&&(!document.activeElement||document.activeElement===document.body||document.activeElement.closest('.termtabs,.terminaltool')))box.current?.focus({preventScroll:true})},[active,write,pane.id])
 function send(cmd){
  if(!cmd.trim()||!write)return
  const verify=x.taskId==='api'&&/^(cargo|npm|pnpm|yarn) test\b/i.test(cmd.trim())
  const server=cmd.trim().match(/^(?:npm|pnpm) run dev(?: -- --port (\d{4}))?$/i)
  const port=server&&Number(server[1]||3000)
  const conflict=busyPorts.includes(port)
  const result=cmd==='^C'?[]:port?conflict?['Port '+port+' is already in use on '+s.devices[x.host].name+'.']:['Preview server · localhost:'+port,'Ctrl+C to stop']:verify?['Checking the release suite…',releaseState(s,device)?.ready?'✓ All '+s.release.total+' checks passed':'Check paused. Review the linked task.']:respond(s,x,pane,cmd)
  if(verify)change(d=>finishRelease(d,device))
  const linked=x.taskId&&pane===agentPane(x)&&s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
  const message=linked&&result[0]?.startsWith('Sample request received')
  if(message&&linked.status==='working'){notify('The current turn is still running. Your draft stays here.');return}
  if(message)run(linked.id,cmd,undefined,x.id)
  patch(session=>{
   const tab=session.tabs.find(p=>p.id===pane.id)
   if(!tab)return
   if(['clear','cls'].includes(cmd.trim())){tab.log=[];tab.clear=true}
   else if(!message)tab.log=[...tab.log.slice(-99),{cmd,lines:result,occupied:conflict?port:null}]
   if(port&&!conflict)tab.port=port
   if(cmd==='^C')delete tab.port
   if(/^cd [\w.-]+$/i.test(cmd.trim()))tab.cwd=cmd.trim().slice(3)==='..'?'':cmd.trim().slice(3)
   if(cmd!=='^C')tab.history=[...tab.history.slice(-99),cmd]
  })
  setText('');setPos(-1)
 }
 const keyboard=e=>{
  if(e.nativeEvent.isComposing||!write)return
  if(e.key==='Enter'){e.preventDefault();send(text)}
  if(e.ctrlKey&&e.key.toLowerCase()==='l'){e.preventDefault();send('clear')}
  if(e.ctrlKey&&e.key.toLowerCase()==='c'&&!window.getSelection()?.toString()&&e.target.selectionEnd===e.target.selectionStart){e.preventDefault();send('^C')}
  if(e.key==='ArrowUp'||e.key==='ArrowDown'){
   if(!pane.history.length||pos<0&&e.key==='ArrowDown')return
   if(pos<0)unsent.current=text
   e.preventDefault();const p=Math.max(-1,Math.min(pane.history.length-1,pos+(e.key==='ArrowUp'?1:-1)))
   setPos(p);setText(p<0?unsent.current:pane.history.at(-1-p))
  }
 }
 function highlight(t){
  const i=t.toLowerCase().indexOf(term.toLowerCase())
  if(!term||i===-1)return t
  return <>{t.slice(0,i)}<mark>{t.slice(i,i+term.length)}</mark>{t.slice(i+term.length)}</>
 }
 return <div className={'pane '+(active?'is-active':'')} onClick={()=>{if(!window.getSelection()?.toString()){if(!active)activate();if(write)box.current?.focus()}}}>
 {split&&<div className="panehead"><I n="terminal" s={13}/>{pane.type}</div>}
 <div className="term-scroll scroller" ref={node}>
 {lines.map(([name,text],idx)=><div className={'termline '+name} key={idx}>{highlight(text)||'\u00a0'}</div>)}
 {occupied&&write&&<div className="port-help row wrap"><Btn kind="soft" onClick={()=>send('npm run dev -- --port '+unused)}>Use port {unused}</Btn>
 <Btn kind="text" onClick={()=>ask('Explain this port conflict',{intent:'explain',agentId:x.id,paneId:pane.id})}><Orb s={18}/>Ask Geni</Btn></div>}
 <label className="prompt"><span title={fullPath(x.host,pane.cwd)}>{isAI(pane.type)?'›':x.host==='pc'?'PS '+(pane.cwd.split(/[\\/]/).filter(Boolean).at(-1)||'\\')+'>':'$'}</span><input aria-label={pane.type+' input'} autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} ref={box} readOnly={!write} value={text} onFocus={()=>{if(!active)activate()}} onKeyDown={keyboard} onChange={e=>setText(e.target.value)} placeholder={write?isAI(pane.type)?'Ask '+pane.type+' or type help':'Type help for commands':'View only'}/></label>
 </div>
 </div>
}
