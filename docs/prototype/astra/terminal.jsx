import {openProject} from './projects.js'
import {CheckAction,CheckProgress} from './work-evidence.jsx'
import {checkCommand} from './work-evidence.js'
import {checkTurn} from './model.js'
import {TerminalPrompt} from './terminal-prompt'
import {submitPrompt,writePrompt,userFirst,interruptMessages,leadExample} from './terminal-talk.js'
import React,{useRef,useState,useEffect,useLayoutEffect} from 'react'
import {accounts,computers,visible,profilesFor,uid,isAI,agentPane,canWrite,newPane,tabName,prepareOutput,taskGroup} from './model'
import {useDesk,MobileActions,ToolMark,Btn,Empty,Top,Status,Host,Dot,Orb,I} from './ui'
import {finishRelease,releaseState} from './attention'
import {Explorer} from './explorer'
import {fullPath} from './projects'
import {Devices} from './tasks'
import {commandOffer,sessionStatus,sessionVisible,archivedOn,sessionEntries,forkOriginal,historyEvents,forkTerminal,forkTitle} from './session-state.js'
import {SavedSession} from './session-continue'
import {SessionPermissionSwitch} from './session-permission.jsx'
import {selectedTeam} from './delegation.js'
import {supportsSessionPermission} from './session-permission.js'

export function Agents(){
 const {s,v,device,show,go,navigate}=useDesk()
 const all=sessionEntries(s,device).filter(x=>v.host==='all'||v.host===x.host)
 const hasArchive=!v.agentQuery&&v.agentFilter==='all'&&computers(s).some(id=>(v.host==='all'||id===v.host)&&archivedOn(s,device,id).length)
 const status=x=>sessionStatus(s,device,x)
 const matching=all.filter(x=>{
  const state=x.readOnly?'idle':status(x)
  const match=v.agentFilter==='all'||v.agentFilter===state||v.agentFilter==='waiting'&&state==='paused'
  const profile=s.profiles.find(p=>p.host===x.host&&p.id===agentPane(x)?.profile)
  return match&&[x.readOnly?forkTitle(x):x.title,x.project,x.tool,...x.tabs.map(t=>t.type),s.devices[x.host].name,accounts[x.account].name,profile?.label,profile?.id].filter(Boolean).join(' ').toLowerCase().includes(v.agentQuery.trim().toLowerCase())
 })
 const rows=[...new Set(matching.map(x=>x.readOnly?forkTerminal(s,device,x)||x:x))]
 // Filters affect the browser. Selecting any row opens that project session.
 const current=all.find(x=>x.id===v.agentId)||all[0]
 React.useEffect(()=>{if(v.agentId!==current?.id)navigate({agentId:current?.id,paneId:v.lastPane?.[current?.id]})},[current?.id,v.agentId])
 const launch=()=>show('newSession',{host:v.host==='all'?'pc':v.host})
 return <>
 <section className="listcol agentcol">
 <header className="listhead">
 <div className="row wrap"><h1 className="grow">Sessions</h1><Btn kind="outline" icon="plus" onClick={launch}>New session</Btn><MobileActions/></div>
 {computers(s).filter(h=>visible(s,device,h)).length>1&&<div className="row"><Devices/></div>}
 <label className="inline-search"><I n="search"/><input value={v.agentQuery} aria-label="Search sessions" placeholder="Search projects or sessions" onChange={e=>navigate({agentQuery:e.target.value})}/>{v.agentQuery&&<button aria-label="Clear search" onClick={()=>navigate({agentQuery:''})}><I n="smallX"/></button>}</label>
 <div className="tabs">{[['all','All'],['working','Working'],['waiting','Needs input'],['ready','Review']].map(([key,label])=><button key={key} className={v.agentFilter===key?'active':''} onClick={()=>navigate({agentFilter:key})}>{label}</button>)}</div></header>
 <div className="grow scroller">
 <Explorer rows={rows}/>
 {!rows.length&&!hasArchive&&<Empty title="No matching sessions" icon="terminal" text="Try a different filter or start a session."><Btn kind="text" onClick={()=>navigate({agentFilter:'all',agentQuery:'',host:'all'})}>Clear session filters</Btn></Empty>}
 </div>
 <div className="listfoot"><button className="row" onClick={()=>show('usage')}><I n="usage"/>Agent usage <span className="grow"/><I n="right" s={14}/></button></div>
 </section>
 <section className="detail terminal-detail">{current?.readOnly?<ForkHistory x={current}/>:current?<><SessionHeader x={current} status={status(current)}/><Terminal key={current.id} x={current}/></>:<><Top><span className="grow">Sessions</span></Top><Empty icon="terminal" title="Open a terminal" text="Choose an agent or start with a plain shell."/></>}</section>
 </>
}

function ForkHistory({x}){
 const {s,device,narrow,go,panel,setPanel}=useDesk()
 const original=forkOriginal(s,device,x)
 const managed=forkTerminal(s,device,x)
 const turns=historyEvents(x),earlier=turns.filter(e=>e.inherited)
 const showEvent=e=><div className="rmp-turn" key={e.id}>
  {e.origin==='person'?<p>{e.text}</p>:<><b>{e.origin==='agent'?<><ToolMark name={x.tool}/>{x.tool}</>:'Imported message'}</b><div>{e.text}</div></>}
 </div>
 return <>
  <Top className="sessiontop">
   {!narrow&&<Btn icon="sidebar" label={panel?'Hide session list':'Show session list'} onClick={()=>setPanel(!panel)}/>}
   <div className="grow headtitle"><strong className="ellipsis">{forkTitle(x)}</strong>
    <div className="meta"><ToolMark name={x.tool} s={15}/>{x.tool}<span>·</span>Read only</div>
   </div>
   {narrow&&<MobileActions/>}
  </Top>
  <div className="grow scroller" aria-label="Saved conversation">
   <div className="fork-history">
    <div className="row wrap fork-origin">
     <div className="grow">{managed?managed.title:original?'Separate conversation from '+original.title:'Saved conversation'}
      <div className="meta">Started at {x.time}{managed?' · Shares this terminal':''}</div>
     </div>
     {original&&<Btn kind="outline" onClick={()=>go('agents',original.id,{host:'all',terminalOnly:true})}>{managed?'Open terminal':'Open original'}</Btn>}
    </div>
    {!!earlier.length&&<details className="fork-earlier"><summary>Earlier messages{original?' from '+original.title:''}</summary>{earlier.map(showEvent)}</details>}
    {turns.filter(e=>!e.inherited).map(showEvent)}
   </div>
  </div>
 </>
}

function SessionTaskActions({x,task}){
 const {s,device,show,go}=useDesk()
 const writer=!x.closed&&!x.frozen&&canWrite(s,x.host,device)
 if(!task)return writer?<Btn kind="outline" icon="link" label="Link task" disabled={!writer} onClick={()=>show('linkTask',{groupId:x.id})}><span className="link-text">Link task</span></Btn>:null
 return <div className="row task-link">
  <Btn kind="soft" icon="tasks" label="Open task" onClick={()=>go('tasks',task.id)}><span className="optional">Open task</span></Btn>
  {writer&&<Btn kind="soft" icon="chevron" size={14} label="Manage task link" onClick={()=>show('unlinkTask',{groupId:x.id,taskId:task.id})}/>}
 </div>
}

function SessionHeader({x,status}){
 const {s,device,show,narrow,focus,setFocus,panel,setPanel}=useDesk()
 const team=selectedTeam(s,x)
 const count=s.rooms?.filter(r=>r.members.includes(x.id)).length||0
 const agent=agentPane(x)
 const teamButton=agent&&device==='desk'&&(count>0||!x.frozen&&!x.closed&&!x.archived)
 const teamLabel=team?'#'+team.name+' · Level '+team.levels[x.id]:count===1?'1 team':count?count+' teams':'New team'
 const task=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 return <Top className="sessiontop">
  {!narrow&&!focus&&<Btn icon="sidebar" label={panel?'Hide session list':'Show session list'} onClick={()=>setPanel(!panel)}/>}
  <div className="grow headtitle"><strong className="ellipsis">{x.title}</strong>
   <div className="meta"><Host id={x.host}/><span>·</span>{accounts[x.account].name}{agent&&!narrow&&<span className="ellipsis agent-profile">· {s.profiles.find(p=>p.id===agent.profile&&p.host===x.host&&p.tool===agent.type)?.label||agent.profile}</span>}</div>
  </div>
  {!focus&&<>
   {!narrow&&task&&<span className="sessioninfo row"><Status value={x.closed?'stopped':status}/></span>}
   {narrow&&<MobileActions/>}
   {agent&&device==='desk'&&<Btn icon="folder" label="Project instructions" onClick={()=>show('rules',{id:x.id})}/>}
   {teamButton&&<Btn icon="team" kind="soft" className="session-teams" label={teamLabel} title={count?'Teams · '+teamLabel:teamLabel}
    disabled={!count&&!canWrite(s,x.host,device)} onClick={()=>count?show('agentLevels',{id:x.id}):show('roomSetup',{lead:x.id})}>
    <span className="ellipsis">{teamLabel}</span>{count>0&&<I n="chevron" s={13}/>}
   </Btn>}
   <SessionTaskActions x={x} task={task}/>
  </>}
  <Btn icon={focus?'shrink':'expand'} label={focus?'Leave focus mode':'Focus terminal'} onClick={()=>setFocus(!focus)}/>
 </Top>
}

function Terminal({x}){
 const {s,v,device,change,show,go,narrow,navigate,remain,focus,setFocus,notify}=useDesk()
 const tab=v.paneId||x.tabs[0].id
 const setTab=paneId=>navigate(old=>({paneId,focusPrompt:x.id,lastPane:{...old.lastPane,[x.id]:paneId}}))
 const [find,setFind]=useState(false),[term,setTerm]=useState('')
 const [splitPct,resize]=useState(51)
 const [conversation,read]=useState(false)
 const wrap=useRef(null)
 const selected=x.tabs.find(t=>t.id===tab)||x.tabs[0]
 const tabBar=useRef()
 useLayoutEffect(()=>{
  const el=tabBar.current?.querySelector('.active')
  if(el&&tabBar.current.offsetWidth)el.scrollIntoView({block:'nearest',inline:'nearest'})
 },[selected.id])
 const online=s.live[x.host]&&(device!=='phone'||s.live.phone)
 const writer=!x.closed&&!x.frozen&&canWrite(s,x.host,device)
 const agent=agentPane(x)
 const forks=s.forkHistory?.filter(h=>forkTerminal(s,device,h)===x)||[]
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
 const split=!x.closed&&canSplit&&x.tabs.length>1?layout.split:false
 const side=selected!==x.tabs[0]?selected:x.tabs.find((t,i)=>i&&t.id===layout.side)||x.tabs.at(-1)
 const shown=split?[x.tabs[0],side]:[selected]
 const patch=fn=>change(d=>{
  const session=d.sessions.find(y=>y.id===x.id)
  if(!session?.closed&&!session?.frozen&&sessionVisible(d,device,session)&&session.host===x.host&&session.account===x.account&&session.project===x.project&&canWrite(d,session.host,device))fn(session)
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
   if(!wrap.current?.offsetWidth||!wrap.current.closest('.terminal-detail').contains(document.activeElement))return
   if(!(e.ctrlKey||e.metaKey)||!e.shiftKey)return
   const k=e.key.toLowerCase()
   if(['d','e','f','t','m'].includes(k)){
    e.preventDefault()
    if(k==='d')toggleSplit('right')
    if(k==='e')toggleSplit('down')
    if(k==='t')add()
    if(k==='f')setFind(x=>!x)
    if(k==='m')setFocus(!focus)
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
 {x.id==='prior-checkout'&&selected===agent&&<div className="terminal-alert row"><CheckAction x={x}/></div>}
 {selected===agent&&checkTurn(s,x.id)&&<div className="terminal-alert row" role="status">{device==='desk'?<CheckProgress run={checkTurn(s,x.id)}/>:<span>Check in progress on {host.name}. Your draft is saved.</span>}</div>}
 {x.returned&&<div className="terminal-alert row"><span className="grow">{x.returned} Draft preserved.</span><Btn kind="text" onClick={()=>go('tasks',x.previousTask||x.taskId)}>View task</Btn></div>}
 {x.frozen?<div className="terminal-alert row"><I n="lock"/><span className="grow">Edits paused · Draft preserved{task?.handoff?.schedule?' · Typing cancels the 3 PM resume':''}</span><Btn kind="text" onClick={()=>go('tasks',x.previousTask||x.taskId)}>View task</Btn></div>:!writer&&!x.closed&&<div className="terminal-alert row"><I n={!online?'offline':'lock'}/><div className="grow">{!online?'Offline · Last screen only.':'Read only · Terminal input is off.'}</div><Btn kind="text" onClick={()=>show('settings',{tab:'devices',host:x.host})}>Devices</Btn></div>}
 {writer&&question&&shown.includes(agent)&&<div role="status" className="terminal-alert row"><div className="grow">The agent needs an answer before it can continue.</div><Btn kind="text" onClick={()=>go('tasks',task.id)}>Open question</Btn></div>}
 {writer&&stopped&&shown.includes(agent)&&<div role="status" className="terminal-alert row"><div className="grow">Resume staging from the original task before sending another request.</div><Btn kind="text" onClick={()=>go('tasks',task.id)}>Review checks</Btn></div>}
 {online&&pending&&<div role="status" className="terminal-alert row">
  <I n="shield"/><div className="grow">{offer?'The agent needs permission for one command.':writer?'Review this request directly on '+host.name+'.':'A command decision is pending on '+host.name+'.'}</div>
  {offer&&<Btn kind="soft" onClick={()=>show('commandReview',{offer})}>Review command</Btn>}
 </div>}
 <div className="terminaltool row">
 <div ref={tabBar} className="termtabs grow">{x.tabs.map((t,i)=><div key={t.id} className={'termtab row '+(selected.id===t.id?'active':'')}><button aria-pressed={selected.id===t.id} title={t.profile||fullPath(x.host,t.cwd)} onClick={()=>choose(t.id)}><ToolMark name={t.type} s={14}/>{tabName(x,t)}</button>{i>0&&!isAI(t.type)&&writer&&<button aria-label={'Close shell '+i} onClick={()=>remove(t.id)}><I n="smallX" s={13}/></button>}</div>)}</div>
 {selected===agent&&forks.length===1?<Btn kind="soft" onClick={()=>go('agents',forks[0].id)}>History</Btn>:
 selected===agent&&forks.length>1?<select aria-label="Conversation history" value="" onChange={e=>{if(e.target.value)go('agents',e.target.value)}}>
  <option disabled value="">History</option>
  {forks.map(h=><option key={h.id} value={h.id}>{forkTitle(h)}</option>)}
 </select>:selected===agent&&(!x.closed||!x.recovery||conversation)&&['Codex','Claude Code'].includes(agent?.type)&&<Btn kind="soft" onClick={()=>read(!conversation)}>{conversation?'Terminal':'Chat'}</Btn>}
 <Btn icon="plus" label="New shell tab" onClick={()=>add()} disabled={!writer}/>
 {canSplit&&<><Btn icon="split" label="Split right" kind={split==='right'?'soft':''} onClick={()=>toggleSplit('right')} disabled={!writer}/><Btn icon="splitDown" label="Split down" kind={split==='down'?'soft':''} onClick={()=>toggleSplit('down')} disabled={!writer}/></>}
 <Btn icon="search" label="Find in terminal" onClick={()=>{setFind(!find);setTerm('')}}/>
 </div>
 {find&&<div className="findterm row"><I n="search"/><input autoFocus placeholder="Find text on screen" value={term} aria-label="Find text on screen" onChange={e=>setTerm(e.target.value)} onKeyDown={e=>{if(e.key==='Escape'){e.stopPropagation();setTerm('');setFind(false)}}}/><Btn icon="smallX" label="Close terminal search" onClick={()=>{setFind(false);setTerm('')}}/></div>}
 <div ref={wrap} className={'terminalwrap grow '+(split||'single')} style={{'--ratio':splitPct+'%'}}>{shown.map((t,i)=><React.Fragment key={t.id}>
 {i===1&&<div className="termdrag" role="separator" tabIndex={0} aria-label="Resize terminal panes" onPointerDown={startResize} onDoubleClick={()=>resize(50)} onKeyDown={e=>{if(e.key.startsWith('Arrow'))resize(Math.max(24,Math.min(76,splitPct+(['ArrowRight','ArrowDown'].includes(e.key)?4:-4))))}}/>}
 <Pane chat={conversation&&t===agent} onRead={()=>read(true)} x={x} pane={t} active={t.id===selected.id} activate={()=>choose(t.id)} write={writer&&!(locked&&t===agent)} patch={patch} term={term} split={!!split}/>
 </React.Fragment>)}</div>
 <div className="termfoot row"><Dot color={online&&!x.closed?'teal':'grey'}/><span>{x.closed?'Stopped':online?'Connected':'Offline'}</span>{!x.closed&&!x.frozen&&selected===agent&&supportsSessionPermission(x)&&<SessionPermissionSwitch x={x}/>}<span className="optional inline"><I n="branch" s={13}/>build</span><span className="grow"/>{task?.id==='api'&&s.drafts.ship?.trim()&&s.inbox.some(m=>m.id==='ship')?<button className="return-reply" onClick={()=>show('send',{mailId:'ship',account:'work',text:s.drafts.ship})}><I n="mail" s={14}/>Review reply</button>:agent&&writer&&!locked&&!isAI(selected.type)&&selected.log.length>0?<button className="ask-master" title="Add the last command and its output to this agent’s draft" onClick={askMaster}><ToolMark name={x.tool} s={14}/>Ask {x.tool}</button>:<span className="term-simulation">Simulated terminal</span>}<button onClick={()=>show('commands')} aria-label="Terminal shortcuts"><I n="keyboard"/></button></div>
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
 if(x.id==='api')return [...out,['prompt-line','› Verify the Friday release'],['',''],['ok-line','GET  /health   200   18ms'],['ok-line','GET  /export   200   47ms'],['subtle','  $ pnpm test release   · staging · '+(s.release.reportRevision||s.release.revision)],[s.release.passed===s.release.total?'ok-line':'accent-line','  '+s.release.passed+' of '+s.release.total+' checks passed'],['',s.release.reportRevision?'Earlier build · No verified staging result for '+s.release.revision:s.release.failed?'✗ New York CSV export failed on staging.':s.release.passed===s.release.total?'✓ CSV export verified. Ready for review.':s.release.stopped?'Staging checks stopped. Resume checks from the task.':'Checking the final export…']]
 if(x.id==='web')return [...out,['prompt-line','› Suggest a welcome headline'],['',''],['','Should I focus on first-time visitors or people coming back to the app?']]
 return checkTurn(s,x.id)||p.log.length?out:[...out,['','Ready for your instructions.'],['subtle','Type help to see the sample commands.']]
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
function Pane({chat,onRead,x,pane,write,active,activate,patch,term,split}){
 const {s,v,go,change,device,run,ask,navigate,notify}=useDesk()
 const busyPorts=s.sessions.filter(o=>o.host===x.host).flatMap(o=>o.tabs.map(t=>t.port)).filter(Boolean)
 const occupied=pane.log.at(-1)?.occupied
 let unused=3000
 while(busyPorts.includes(unused))unused++
 const node=useRef(),box=useRef(),[pos,setPos]=useState(-1)
 const key=[device,x.id,pane.id].join(':')
 // History is a preview. Browsing it cannot overwrite the saved draft or its mentions.
 useEffect(()=>{if(!active)setPos(-1)},[active])
 const recalling=pos>=0
 const text=recalling?pane.history.at(-1-pos)||'':s.drafts[key]||''
 useEffect(()=>{
  if(v.focusPrompt===x.id&&write&&active&&box.current?.offsetWidth){box.current.focus({preventScroll:true});navigate({focusPrompt:null})}
 },[v.focusPrompt,x.id,write,active])
 function setText(value){change(d=>writePrompt(d,key,value))}
 const saved=x.closed&&(x.conversation==='first'||x.recovery&&!chat)
 const lines=pane.clear||saved?[]:example(x,pane,s)
 for(const log of pane.log){
  lines.push(['prompt-line','› '+log.cmd],
   ...log.lines.map(t=>[log.grid?'grid-line':t.startsWith('✓')||t.startsWith('+')?'ok-line':t.startsWith('-')?'red':'',t]))
 }
 useLayoutEffect(()=>{if(node.current)node.current.scrollTop=node.current.scrollHeight},[pane.log.length,pane.log.at(-1)?.lines.length,pane.clear,write,split,chat])
 useLayoutEffect(()=>{if(term)node.current.querySelector('mark')?.scrollIntoView({block:'nearest'})},[term])
 useEffect(()=>{if(write&&active&&box.current?.offsetWidth&&(!document.activeElement||document.activeElement===document.body||document.activeElement.closest('.termtabs,.terminaltool')))box.current?.focus({preventScroll:true})},[active,write,pane.id])
 function send(cmd){
  if(!cmd.trim()||!write)return
  if(!isAI(pane.type)&&/^(claude|codex)$/i.test(cmd.trim())){
   const tool=cmd.trim().toLowerCase()==='claude'?'Claude Code':'Codex'
   const profile=profilesFor(x.host,x.account,s).find(p=>p.tool===tool)
   const id=uid()
   if(!profile||!change(d=>{
    if(!openProject(d,{host:x.host,folder:pane.cwd,account:x.account},{title:tool+' · '+pane.cwd,profile:profile.id,tool},device,id))return false
    if(!recalling&&d.drafts[key]===cmd)writePrompt(d,key,'')
    const shell=d.sessions.find(row=>row.id===x.id)?.tabs.find(tab=>tab.id===pane.id)
    if(shell){shell.log.push({cmd,lines:['Opened '+tool+' in this folder.']});shell.history.push(cmd)}
    return true
   })){notify('Check the folder and installed profile before launching.');return}
   go('agents',id,{focusPrompt:id})
   return
  }
  const verify=x.taskId==='api'&&/^(cargo|npm|pnpm|yarn) test\b/i.test(cmd.trim())
  const server=cmd.trim().match(/^(?:npm|pnpm) run dev(?: -- --port (\d{4}))?$/i)
  const port=server&&Number(server[1]||3000)
  const conflict=busyPorts.includes(port)
  const result=cmd==='^C'?[]:port?conflict?['Port '+port+' is already in use on '+s.devices[x.host].name+'.']:['Preview server · localhost:'+port,'Ctrl+C to stop']:verify?['Checking the release suite…',releaseState(s,device)?.ready?'✓ All '+s.release.total+' checks passed':'Check paused. Review the linked task.']:respond(s,x,pane,cmd)
  if(verify)change(d=>finishRelease(d,device))
  const linked=x.taskId&&pane===agentPane(x)&&s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
  // Follow-up questions belong in this terminal. They do not rerun or reopen
  // a finished check, even while a separate reply to the requester is pending.
  const message=linked&&!linked.proof?.source&&linked.status!=='done'&&result[0]?.startsWith('Sample request received')
  if(message&&linked.status==='working'){notify('The current turn is still running. Your draft stays here.');return}
  if(message&&!run(linked.id,cmd,undefined,x.id)){notify('This turn could not start. Your draft is saved.');return}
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
  if(!recalling&&cmd===text)setText('')
  setPos(-1)
 }
 const keyboard=(e,warn)=>{
  if(e.nativeEvent.isComposing||!write)return
  const check=pane===agentPane(x)&&checkTurn(s,x.id)
  if(check&&(e.key==='Escape'||e.ctrlKey&&e.key.toLowerCase()==='c'&&!window.getSelection()?.toString()&&e.target.selectionEnd===e.target.selectionStart)){
   e.preventDefault();e.stopPropagation()
   if(device!=='desk'){notify('Stop this check on your computer.');return}
   if(change(d=>checkCommand(d,device,check,'stop')))notify('Check stopped. Your draft is saved.')
   return
  }
  if(e.key==='Enter'){
   e.preventDefault()
   if(check){notify('Finish or stop the check first. Your draft is saved.');return}
   if(isAI(pane.type)&&text.trim()&&(!recalling&&s.promptRefs?.[key]?.length||s.deliveryExample==='leader'&&text.trim()===leadExample||/^\s*(?:please\s+)?(?:ask|work with|talk to|message)\s+/i.test(text))){
    const result=change(d=>submitPrompt(d,device,x.id,text,recalling))
    if(result){if(result.error)warn(result.error);else setPos(-1);return}
   }
   if(isAI(pane.type)&&s.talkLog?.length&&change(d=>userFirst(d,device,x.id,text,recalling))){setPos(-1);return}
   send(text)
  }
  if(e.key==='Escape'&&isAI(pane.type)&&s.talkLog?.some(q=>q.to===x.id&&!q.user&&q.state==='running')){
   if(change(d=>interruptMessages(d,device,x.id))){e.preventDefault();e.stopPropagation();return}
  }
  if(e.ctrlKey&&e.key.toLowerCase()==='l'){e.preventDefault();send('clear')}
  if(e.ctrlKey&&e.key.toLowerCase()==='c'&&!window.getSelection()?.toString()&&e.target.selectionEnd===e.target.selectionStart){
   e.preventDefault()
   if(isAI(pane.type)&&change(d=>interruptMessages(d,device,x.id)))return
   send('^C')
  }
  if(e.key==='ArrowUp'||e.key==='ArrowDown'){
   if(!pane.history.length||pos<0&&e.key==='ArrowDown')return
   e.preventDefault();const p=Math.max(-1,Math.min(pane.history.length-1,pos+(e.key==='ArrowUp'?1:-1)))
   setPos(p)
  }
 }
 function highlight(t){
  const i=t.toLowerCase().indexOf(term.toLowerCase())
  if(!term||i===-1)return t
  return <>{t.slice(0,i)}<mark>{t.slice(i,i+term.length)}</mark>{t.slice(i+term.length)}</>
 }
 return <div className={'pane '+(active?'is-active ':'')+(saved||chat?'conversation-pane':'')} onClick={()=>{if(!window.getSelection()?.toString()){if(!active)activate();if(write)box.current?.focus()}}}>
 {split&&<div className="panehead"><I n="terminal" s={13}/>{pane.type}</div>}
 <div className={'term-scroll scroller'+(chat?' rmp-chat':'')} ref={node}>
 {saved?<SavedSession x={x} onRead={onRead}/>:chat?<Conversation {...{x,pane,s,highlight}}/>:lines.map(([name,text],idx)=><div className={'termline '+name} key={idx}>{highlight(text)||'\u00a0'}</div>)}
 {occupied&&write&&<div className="port-help row wrap"><Btn kind="soft" onClick={()=>send('npm run dev -- --port '+unused)}>Use port {unused}</Btn>
 <Btn kind="text" onClick={()=>ask('Explain this port conflict',{intent:'explain',agentId:x.id,paneId:pane.id})}><Orb s={18}/>Ask Geni</Btn></div>}
 </div>
 {!saved&&<TerminalPrompt {...{x,pane,write,box,text,keyboard,activate,active,recalling}} draftKey={key} resetHistory={()=>setPos(-1)}/>}
 </div>
}

function Conversation({x,pane,s,highlight}){
 if(x.closed&&x.recovery)return <div>
  <div className="meta">Messages saved by Togle</div>
  {pane.log.map((item,i)=><div className="rmp-turn" key={i}><p>{highlight(item.cmd||'')}</p></div>)}
  {x.recovery.state==='verified'&&<div className="meta">Continue to load replies from the original {pane.type} conversation.</div>}
 </div>
 const t=s.tasks.find(t=>t.id===x.taskId&&taskGroup(s,t)===x)
 const first=x.id==='store'||x.id==='web'||x.id==='api'||x.id==='release'
 const turns=[...first&&t?[{cmd:t.prompt,lines:[t.answer||t.progress||'Waiting for an answer.']}]:[],...pane.log]
 return <div><div className="meta">You and {pane.type} · Same terminal session</div>
 {!turns.length&&<p>New messages will appear here. Open Terminal for the full screen.</p>}
 {turns.map((item,i)=><div className="rmp-turn" key={i}><p>{highlight(item.cmd||'')}</p>
  <b><ToolMark name={pane.type}/> {pane.type}</b>
  <div>{highlight(item.lines.join('\n')||'Working…')}</div></div>)}
 </div>
}
