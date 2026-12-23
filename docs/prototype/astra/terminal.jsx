import React,{useRef,useState,useEffect,useLayoutEffect} from 'react'
import {hosts,accounts,uid,isAI,visible,states} from './model'
import {useDesk,ToolMark,Btn,Empty,Top,Status,Host,Dot,Orb,I} from './ui'
import {finishRelease,releaseState} from './attention'
import {Devices} from './tasks'

export function Agents(){
 const {s,v,device,show,navigate,narrow,panel,setPanel,select}=useDesk()
 const all=s.sessions.filter(x=>visible(s,device,x.host)&&(v.host==='all'||v.host===x.host))
 const status=x=>s.tasks.find(t=>t.id===x.taskId)?.status||'idle'
 const rows=all.filter(x=>(v.agentFilter==='all'||v.agentFilter===status(x))&&[x.title,x.project,x.tool,hosts[x.host].name].join(' ').toLowerCase().includes(v.agentQuery.toLowerCase()))
 const current=rows.find(x=>x.id===v.agentId)||rows[0]
 React.useEffect(()=>{if(v.agentId!==current?.id)navigate({agentId:current?.id})},[current?.id,v.agentId])
 const launch=plain=>show('newSession',{host:v.host==='all'?'pc':v.host,plain})
 return <>
 <section className="listcol agentcol">
 <header className="listhead">
 <div className="row"><h1 className="grow">Agents</h1><Btn label="Inbox and calendar agents" icon="plug" onClick={()=>show('settings')}/><Btn label="Agent usage" icon="usage" onClick={()=>show('usage')}/><Btn label="Manage devices" icon="settings" onClick={()=>show('settings',{tab:'devices'})}/></div>
 <div className="row"><Devices/><span className="grow"/><Btn kind="quiet" icon="shell" label="New plain terminal" onClick={()=>launch(true)}>Shell</Btn></div>
 <button className="add-task" onClick={()=>launch(false)}><I n="plus"/>New session</button>
 <label className="inline-search"><I n="search"/><input value={v.agentQuery} aria-label="Search sessions" placeholder="Search projects or sessions" onChange={e=>navigate({agentQuery:e.target.value})}/>{v.agentQuery&&<button aria-label="Clear search" onClick={()=>navigate({agentQuery:''})}><I n="smallX"/></button>}</label>
 <div className="tabs">{[['all','All'],['working','Working'],['waiting','Waiting'],['ready','Review']].map(([key,label])=><button key={key} className={v.agentFilter===key?'active':''} onClick={()=>navigate({agentFilter:key})}>{label}</button>)}</div></header>
 <div className="grow scroller">
 {['pc','vps'].map(h=>{
  const entries=rows.filter(x=>x.host===h)
  return entries.length>0&&<section key={h} className="agentgroup"><button className="sectionCap" onClick={()=>show('settings',{tab:'devices',host:h})}><I n={hosts[h].icon} s={15}/>{hosts[h].name}<Dot color={s.live[h]?'teal':'grey'}/><span className="grow"/>{s.live[h]?entries.length:'Offline'}</button>
   {entries.map(x=><button className={'taskrow '+((!narrow||v.detail)&&x.id===current?.id?'selected':'')} key={x.id} onClick={()=>select('agentId',x.id)}>
    <ToolMark name={x.tool} s={18}/><div className="grow"><div className="row"><b className="ellipsis grow">{x.title}</b><span className="tool-account">{accounts[x.account].name}</span></div><div className="row"><Status value={status(x)}/><span className="meta ellipsis">{x.tool}</span></div></div>
   </button>)}</section>
 })}
 {!rows.length&&<Empty title="No matching sessions" icon="terminal" text="Try a different filter or start a session."/>}
 </div>
 <div className="listfoot"><button className="row" onClick={()=>show('usage')}><I n="usage"/>Agent usage <span className="grow"/><I n="right" s={14}/></button></div>
 </section>
 <section className="detail terminal-detail">{current?<Terminal key={current.id} x={current} status={status(current)}/>:<><Top>Agent terminal</Top><Empty icon="terminal" title="Open a terminal" text="Choose an agent or start with a plain shell."><Btn kind="primary" onClick={()=>launch(true)}>New terminal</Btn></Empty></>}</section></>
}
function Terminal({x,status}){
 const {s,v,device,change,go,show,narrow,remain,focus,setFocus,notify,panel,setPanel,ask}=useDesk()
 const [tab,setTab]=useState('root'),[find,setFind]=useState(false),[term,setTerm]=useState('')
 const [changes,showChanges]=useState(false)
 const [splitPct,resize]=useState(51)
 const wrap=useRef(null)
 const selected=x.tabs.find(t=>t.id===tab)||x.tabs[0]
 const online=s.live[x.host]&&(device!=='phone'||s.live.phone)
 const allowed=device==='desk'||s.grants[x.host].terminal
 const mine=x.owner===device
 const writer=mine&&allowed&&online
 const canSplit=!narrow&&remain>720
 const split=canSplit&&x.tabs.length>1?x.split:false
 const side=x.tabs.find(t=>t.id===x.side)||x.tabs.at(-1)
 const shown=split?[x.tabs[0],side]:[selected]
 const patch=fn=>change(d=>{const session=d.sessions.find(y=>y.id===x.id);if(session)fn(session)})
 const host=hosts[x.host]
 function add(split=false){
  if(!writer)return
  const id=uid()
  patch(session=>{session.tabs.push({id,type:host.shell,log:[],history:[],cwd:x.project});session.side=id;session.split=split})
  setTab(id)
 }
 function choose(id){setTab(id);if(id!=='root'&&split)patch(o=>{if(writer)o.side=id})}
 function remove(id){
  if(id==='root'||!writer)return
  patch(session=>{session.tabs=session.tabs.filter(t=>t.id!==id);if(session.tabs.length===1)session.split=false;session.side=session.tabs.at(-1).id})
  if(id===tab)setTab('root')
 }
 function toggleSplit(dir){
  if(!writer||!canSplit)return
  if(x.tabs.length===1)add(dir)
  else patch(session=>{session.split=x.split===dir?false:dir;if(selected.id!=='root')session.side=selected.id})
 }
 function startResize(e){
  e.preventDefault();const rect=wrap.current.getBoundingClientRect()
  const move=ev=>resize(Math.max(24,Math.min(76,(split==='down'?(ev.clientY-rect.top)/rect.height:(ev.clientX-rect.left)/rect.width)*100)))
  const finish=()=>{window.removeEventListener('pointermove',move);window.removeEventListener('pointerup',finish)}
  window.addEventListener('pointermove',move);window.addEventListener('pointerup',finish)
 }
 useEffect(()=>{
  function handle(e){
   if(!wrap.current?.offsetWidth||!wrap.current.closest('.workspace').contains(document.activeElement))return
   if(document.activeElement.closest('.modal,.dock,.listcol,.rail'))return
   if(!(e.ctrlKey||e.metaKey)||!e.shiftKey)return
   const k=e.key.toLowerCase()
   if(['d','e','f','t','m'].includes(k)){
    e.preventDefault()
    if(k==='d')toggleSplit('right')
    if(k==='e')toggleSplit('down')
    if(k==='t')add()
    if(k==='f')setFind(x=>!x)
    if(k==='m'){showChanges(false);setFocus(!focus)}
   }
  }
  window.addEventListener('keydown',handle)
  return()=>window.removeEventListener('keydown',handle)
 })
 const control=()=>{if(mine){patch(o=>{o.owner=device==='phone'?'desk':null});notify(device==='phone'?'Control returned to desktop':'Input released. Session still running.')}else if(x.owner)show('handoff',{session:x});else{patch(o=>{o.owner=device});notify('You have terminal control')}}
 return <>
 <Top className="sessiontop">
 {!narrow&&!focus&&<Btn icon="sidebar" label={panel?'Hide session list':'Show session list'} onClick={()=>setPanel(!panel)}/>}
 <div className="grow headtitle"><strong className="ellipsis">{x.title}</strong><div className="meta"><Host id={x.host}/><span>·</span>{accounts[x.account].name}</div></div>
 {!narrow&&!focus&&<span className="sessioninfo row"><Status value={status}/>{allowed&&online&&<Btn kind={mine?'quiet':'soft'} onClick={control}>{mine?'Release input':'Take control'}</Btn>}<Btn icon="geniSpark" label="Ask Geni about output" onClick={()=>ask('Explain the latest output',{intent:'explain',agentId:x.id,paneId:selected.id})}/></span>}
 {x.id==='store'&&!focus&&<Btn kind={changes?'soft':'outline'} icon="branch" label="Review changes" aria-pressed={changes} onClick={()=>showChanges(!changes)}><span className="optional">Changes · 2</span></Btn>}
 {x.taskId&&!focus&&<Btn kind="soft" icon="tasks" label="Open task" onClick={()=>go('tasks',x.taskId)}><span className="optional">Open task</span></Btn>}
 <Btn icon={focus?'shrink':'expand'} label={focus?'Leave focus mode':'Focus terminal'} onClick={()=>{showChanges(false);setFocus(!focus)}}/>
 </Top>
 {narrow&&<div className="sessioninfo row">
 <Status value={status}/><span className="inline"><ToolMark name={x.tool}/>{x.tool}</span>
 <span className="grow"/>
 {allowed&&online&&<Btn kind={mine?'outline':'primary'} onClick={control}>{mine?(device==='phone'?'Hand back':'Release input'):'Take control'}</Btn>}
 </div>}
 {!writer&&<div className="terminal-alert row"><I n={!online?'offline':'lock'}/><div className="grow">{!online?'Offline · Last screen only. Input is paused.':!allowed?'Read only · Terminal control is off.':'Viewing · '+(x.owner==='desk'?'Desktop controls input':x.owner==='phone'?'Phone controls input':'Input released')}</div>{(!allowed||!online)&&<Btn kind="text" onClick={()=>show('settings',{tab:'devices',host:x.host})}>Devices</Btn>}</div>}
 {changes&&<section className="change-review scroller grow">
 <div className="row"><h3 className="grow">Local changes · build</h3><Btn icon="smallX" label="Close changes" onClick={()=>showChanges(false)}/></div>
 <p>Two files changed in Storefront. All 18 export tests passed.</p>
 <b>src/reports/export.ts</b>
 <pre className="minus-line">− const day = date.toISOString().slice(0, 10)</pre><pre className="plus-line">+ const day = localDate(date, report.timeZone)</pre>
 <b>tests/export.test.ts</b>
 <pre className="plus-line">+ checkExportDate(['Asia/Tokyo', 'Europe/Berlin', 'America/New_York'])</pre>
 <Btn kind="soft" icon="terminal" onClick={()=>showChanges(false)}>Back to terminal</Btn>
 </section>}
 <div className="terminaltool row" hidden={changes}>
 <div className="termtabs grow">{x.tabs.map((t,i)=><div key={t.id} className={'termtab row '+(selected.id===t.id?'active':'')}><button onClick={()=>choose(t.id)}><I n="terminal" s={14}/>{t.type}{i>0?' '+i:''}</button>{i>0&&writer&&<button aria-label={'Close shell '+i} onClick={()=>remove(t.id)}><I n="smallX" s={13}/></button>}</div>)}</div>
 <Btn icon="plus" label="New shell tab" onClick={()=>add()} disabled={!writer}/>
 {canSplit&&<><Btn icon="split" label="Split right" kind={split==='right'?'soft':''} onClick={()=>toggleSplit('right')} disabled={!writer}/><Btn icon="splitDown" label="Split down" kind={split==='down'?'soft':''} onClick={()=>toggleSplit('down')} disabled={!writer}/></>}
 <Btn icon="search" label="Find in terminal" onClick={()=>{setFind(!find);setTerm('')}}/>
 </div>
 {find&&!changes&&<div className="findterm row"><I n="search"/><input autoFocus placeholder="Find text on screen" value={term} aria-label="Find text on screen" onChange={e=>setTerm(e.target.value)} onKeyDown={e=>{if(e.key==='Escape'){setTerm('');setFind(false)}}}/><Btn icon="smallX" label="Close terminal search" onClick={()=>{setFind(false);setTerm('')}}/></div>}
 <div hidden={changes} ref={wrap} className={'terminalwrap grow '+(split||'single')} style={{'--ratio':splitPct+'%'}}>{shown.map((t,i)=><React.Fragment key={t.id}>
 {i===1&&<div className="termdrag" role="separator" tabIndex={0} aria-label="Resize terminal panes" onPointerDown={startResize} onDoubleClick={()=>resize(50)} onKeyDown={e=>{if(e.key.startsWith('Arrow'))resize(Math.max(24,Math.min(76,splitPct+(['ArrowRight','ArrowDown'].includes(e.key)?4:-4))))}}/>}
 <Pane x={x} pane={t} active={t.id===selected.id} activate={()=>choose(t.id)} write={writer} patch={patch} term={term} split={!!split}/>
 </React.Fragment>)}</div>
 <div className="termfoot row" hidden={changes}><Dot color={online?'teal':'grey'}/><span>{online?'Connected':'Offline'}</span><span className="optional inline"><I n="branch" s={13}/>build</span><span className="grow"/><span>Simulated terminal</span><button onClick={()=>show('commands')} aria-label="Terminal shortcuts"><I n="keyboard"/></button></div>
 </>
}
function example(x,p,s){
 const home=hosts[x.host].path+p.cwd
 const path=x.host==='pc'?'PS '+home+'> ':'alex@tsol '+home+' $ '
 if(p.id!=='root'||!isAI(x.tool))return [['tone','Togle Shell  /  '+hosts[x.host].shell],['subtle',hosts[x.host].os+' · '+hosts[x.host].name],['',''],['subtle','Try pwd, ls, git status, or cargo test.']]
 const out=[['subtle',path+x.tool.toLowerCase().split(' ')[0]],['',''],['tone','  ✦  '+x.tool+'  ·  '+accounts[x.account].name],['subtle','     '+home],['','']]
 if(x.id==='store')return [...out,['prompt-line','› Fix dates in CSV exports'],['',''],['','• I found the conversion in export.ts. The exporter used UTC before choosing a date.'],['',''],['accent-line','  Edited src/reports/export.ts'],['minus-line','  − const day = date.toISOString().slice(0, 10)'],['plus-line','  + const day = localDate(date, report.timeZone)'],['',''],['','• Checked the date in each report’s time zone.'],['subtle','  $ pnpm test export'],['',''],['ok-line','  ✓  Tokyo        00:15 JST'],['ok-line','  ✓  Berlin       01:30 CEST'],['ok-line','  ✓  New York     23:45 EDT'],['',''],['ok-line','  18 passed  ·  0 failed  ·  0.84s'],['',''],['','The patch is ready for review. Changes are local.']]
 if(x.id==='release')return [...out,['prompt-line','› Draft customer release notes'],['',''],['','• Reading the changes since the last release…'],['subtle','  $ git log --oneline -8']]
 if(x.id==='api')return [...out,['prompt-line','› Verify the Friday release'],['',''],['ok-line','GET  /health   200   18ms'],['ok-line','GET  /export   200   47ms'],['subtle','  $ pnpm test release'],[s.release.passed===s.release.total?'ok-line':'accent-line','  '+s.release.passed+' of '+s.release.total+' checks passed'],['',s.release.passed===s.release.total?'✓ CSV export verified. Ready for review.':'Checking the final export…']]
 if(x.id==='web')return [...out,['prompt-line','› Suggest a welcome headline'],['',''],['','Should I focus on first-time visitors or people coming back to the app?']]
 return [...out,['','Ready for your instructions.'],['subtle','Type help to see the sample commands.']]
}
function respond(x,p,cmd){
 const k=cmd.trim().toLowerCase()
 if(k==='help'||k==='/help')return ['Available in this preview','  pwd   ls   cd <folder>   whoami   hostname','  git status    git branch    git diff','  cargo test    pnpm test     npm run dev    clear']
 if(k==='pwd')return [hosts[x.host].path+p.cwd]
 if(k==='hostname')return [x.host==='pc'?'STUDIO-PC':'tsol']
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
 const {s,change,device,run,ask}=useDesk()
 const busyPorts=s.sessions.filter(o=>o.host===x.host).flatMap(o=>o.tabs.map(t=>t.port)).filter(Boolean)
 const occupied=pane.log.at(-1)?.occupied
 let unused=3000
 while(busyPorts.includes(unused))unused++
 const node=useRef(),box=useRef(),[pos,setPos]=useState(-1)
 const key=[device,x.id,pane.id].join(':')
 const text=s.drafts[key]||''
 function setText(value){change(d=>{d.drafts[key]=value})}
 const lines=pane.clear?[]:example(x,pane,s)
 for(const log of pane.log)lines.push(['prompt-line','› '+log.cmd],...log.lines.map(t=>[t.startsWith('✓')||t.startsWith('+')?'ok-line':t.startsWith('-')?'red':'',t]))
 useLayoutEffect(()=>{if(node.current)node.current.scrollTop=node.current.scrollHeight},[pane.log.length,pane.log.at(-1)?.lines.length,pane.clear,write,split])
 useLayoutEffect(()=>{if(term)node.current.querySelector('mark')?.scrollIntoView({block:'nearest'})},[term])
 useEffect(()=>{if(write&&active&&box.current?.offsetWidth&&(!document.activeElement||document.activeElement===document.body||document.activeElement.closest('.termtabs,.terminaltool')))box.current?.focus({preventScroll:true})},[active,write,pane.id])
 function send(cmd){
  if(!cmd.trim()||!write)return
  const verify=x.id==='api'&&/^(cargo|npm|pnpm|yarn) test\b/i.test(cmd.trim())
  const server=cmd.trim().match(/^(?:npm|pnpm) run dev(?: -- --port (\d{4}))?$/i)
  const port=server&&Number(server[1]||3000)
  const conflict=busyPorts.includes(port)
  const result=cmd==='^C'?[]:port?conflict?['Port '+port+' is already in use on '+hosts[x.host].name+'.']:['Preview server · localhost:'+port,'Ctrl+C to stop']:verify?['Checking the release suite…',releaseState(s,device)?.ready?'✓ All '+s.release.total+' checks passed':'Check paused. Review the linked task.']:respond(x,pane,cmd)
  if(verify)change(d=>finishRelease(d))
  const linked=pane.id==='root'&&isAI(pane.type)&&s.tasks.find(t=>t.id===x.taskId)
  const message=linked&&result[0]?.startsWith('Sample request received')&&linked.status!=='working'
  if(message)run(linked.id,cmd)
  patch(session=>{
   if(session.owner!==device)return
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
  if(e.nativeEvent.isComposing)return
  if(e.key==='Enter'){e.preventDefault();send(text)}
  if(e.ctrlKey&&e.key.toLowerCase()==='l'){e.preventDefault();send('clear')}
  if(e.ctrlKey&&e.key.toLowerCase()==='c'&&!window.getSelection()?.toString()&&e.target.selectionEnd===e.target.selectionStart){e.preventDefault();send('^C')}
  if(e.key==='ArrowUp'||e.key==='ArrowDown'){
   e.preventDefault();const p=Math.max(-1,Math.min(pane.history.length-1,pos+(e.key==='ArrowUp'?1:-1)))
   setPos(p);setText(p<0?'':pane.history.at(-1-p))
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
 <label className="prompt"><span>{isAI(pane.type)?'›':x.host==='pc'?'PS '+(pane.cwd||'\\')+'>':'$'}</span><input aria-label={pane.type+' input'} autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} ref={box} readOnly={!write} value={text} onFocus={()=>{if(!active)activate()}} onKeyDown={keyboard} onChange={e=>setText(e.target.value)} placeholder={write?isAI(pane.type)?'Ask '+pane.type+' or type help':'Type help for commands':'View only'}/></label>
 </div>
 </div>
}
