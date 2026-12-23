import React,{useState} from 'react'
import {accounts,appointments,hosts,pages,primaryPages,states} from './model'
import {attention,mailGroup} from './attention'
import {art,Btn,Seg,Choice,Orb,Avatar,I,Dot,keyName,Status,ToolMark,useDesk} from './ui'

export const scenarios=[['daily','Daily workspace'],['setup','First launch'],['expired','Access expired'],['missing','Missing MCP tool'],['offline','TSOL offline']]
export const steps=[
 ['setup','First launch','Manual setup','Start typing while Geni finds your agents.','Type pwd, then edit the plan.'],
 ['today','Today','Separate badges','See every decision in one list.','Answer the waiting agent.'],
 ['tasks','Tasks','Technical details','Follow the conversation in plain language.','Open the linked agent.'],
 ['inbox','Inbox','Copying test results','Draft a reply using live agent progress.','Open Maya’s Friday question and wait for the last check.'],
 ['meetings','Calendar','Comparing calendars','Find a free slot across accounts.','Find a time with Maya and Leo.'],
 ['agents','Terminal','Lost sessions','The first tab stays attached to the agent.','Split right and run git status.'],
 ['devices','Devices','Unclear dependencies','See what needs each computer.','Manage TSOL and simulate going offline.'],
 ['phone','Phone','Duplicate requests','One answer updates both screens.','Answer on the phone and watch the desktop.']
]
export const slug=key=>({agents:'terminal',meetings:'calendar',setup:'start'}[key]||key)
export function PreviewBar({step,jump,layout,setLayout,mode,reset,theme,setTheme,guide,setGuide,setFull}){
 const [expanded,setExpanded]=useState(false)
 const [,,before,why,trial]=steps.find(([id])=>id===step)||steps[1]
 const tryIt=step==='inbox'&&['expired','missing'].includes(mode)?'Check the calendar agent in Maya’s launch review.':step==='agents'&&mode==='offline'?'Open Devices to reconnect TSOL.':layout==='phone'&&step==='agents'?'Take control, then hand it back.':layout==='phone'&&step==='phone'?'Answer the waiting agent.':layout==='phone'&&step==='setup'?'Review the plan or open the terminal.':trial
 const index=steps.findIndex(([k])=>k===step)
 const views=[['desk','Desktop','monitor'],['both','Both','both'],['phone','Phone','phone']]
 return <header className={'previewbar'+(expanded?' options-open':'')}>
 <div className="mini-tour row">
  <span className="signature">Astra</span>
  {guide?<Btn kind="quiet" icon="left" onClick={()=>setGuide(false)}>Design</Btn>:<Choice small label="Walkthrough step" options={steps} value={step} set={key=>{setExpanded(false);jump(key)}}/>}
  <span className="grow"/>
  {!guide&&<Btn label="Research" icon="book" onClick={()=>{setExpanded(false);setGuide(true)}}/>}
  <Btn label="Preview options" icon="sliders" aria-expanded={expanded} onClick={()=>setExpanded(!expanded)}/>
  {!guide&&<Btn label="Hide preview controls" icon="expand" onClick={()=>{setExpanded(false);setFull(true)}}/>}
 </div>
 <div className="preview-line row">
 <div className="signature"><span className="astraGlyph" aria-hidden="true"><svg width="22" height="22" viewBox="0 0 24 24"><path fill="currentColor" d="M12 0Q12.8 11.1 24 12Q12.8 12.9 12 24Q11.2 12.9 0 12Q11.2 11.1 12 0Z"/><circle cx="19.5" cy="4.5" r="1.5" fill="currentColor"/></svg></span>Astra</div>
 <Seg className="design-toggle" options={[['design','Design'],['research','Research']]} label="Design or research" value={guide?'research':'design'} set={key=>setGuide(key==='research')}/>
 {!guide&&<><nav className="tour-steps" aria-label="Walkthrough">{steps.map(([id,name])=><button key={id} onClick={()=>jump(id)} aria-current={step===id?'step':undefined}>{name}</button>)}</nav>
 <Choice small label="Walkthrough step" options={steps} value={step} set={jump}/>
 <div className="grow"/>
 <Seg options={views} value={layout} label="Preview device" set={setLayout} className="device-buttons"/></>}
 {guide&&<div className="grow"/>}
 <div className="previewtools row">
 <Btn icon={theme==='dark'?'sun':'moon'} label={theme==='dark'?'Light theme':'Dark theme'} onClick={()=>setTheme(t=>t==='dark'?'light':'dark')}/>
 {!guide&&<><Btn label="Reset prototype" icon="retry" onClick={()=>reset(mode,step)}/><Btn className="full-preview" icon="expand" label="Hide preview controls" onClick={()=>setFull(true)}/></>}
 </div></div>
 {!guide&&<div className="walk-note row"><span className="reason"><b>Before</b>{before}</span><span className="benefit"><b>After</b>{why}</span><span className="exercise"><b>Try</b>{tryIt}</span><span className="grow"/>
 <Choice options={scenarios} value={mode} set={val=>reset(val)} label="Preview scenario" small/>
 <button className="next-step" onClick={()=>jump(steps[(index+1)%steps.length][0])} aria-label="Next walkthrough step"><span>{steps[(index+1)%steps.length][1]}</span><I n="arrowRight" s={14}/></button></div>}
 </header>
}
export function Navigation({toggleGeni}){
 const {device,s,v,go,show,narrow,geni,navigate,panel,setPanel}=useDesk()
 function toggleRail(){
  if(v.page==='agents'&&panel){setPanel(false);navigate({rail:false})}
  else navigate({rail:!v.rail})
 }
 const [collapsed,set]=useState({})
 const total=attention(s,device).length
 const next=appointments(s).find(e=>!e.day&&e.at>=555)
 const mail=s.mail.filter(m=>mailGroup(s,m,device)==='Your turn').length
 const nav=primaryPages(narrow).map(([id,name,icon])=><button key={id} title={name+' · Alt+'+(pages.findIndex(p=>p[0]===id)+1)} className={'navitem '+(id===v.page?'chosen':'')} aria-label={name} aria-current={id===v.page?'page':undefined} onClick={()=>go(id,null,id==='meetings'?{calMode:'week'}:{})}>
  <I n={icon} s={narrow?20:17}/><span>{name}</span>{id==='today'&&total>0&&<b className="count tasks">{total}</b>}
  {!narrow&&id==='inbox'&&mail>0&&<small>{mail} to answer</small>}
  {!narrow&&id==='meetings'&&next&&<small>In {next.at-555} min</small>}
 </button>)
 if(narrow)return <nav className="phone-nav" aria-label="Main">{nav}</nav>
 return <aside className="rail">
 <div className="brand row"><button className="brandname" title="Toggle navigation" aria-label="Toggle navigation" onClick={toggleRail}><img src={art.icon} alt=""/><strong>Togle</strong></button><Btn icon="sidebar" size={16} label="Collapse navigation" kind="muted" onClick={()=>navigate({rail:true})}/></div>
 <button className="navitem find" onClick={()=>show('palette')} title="Search and commands" aria-label="Search and commands"><I n="search" s={17}/><span>Jump to…</span><kbd>{keyName} K</kbd></button>
 <button className={'open-geni '+(geni?'active':'')} title="Ask Geni · Alt+G" aria-label="Ask Geni" onClick={toggleGeni}><Orb s={22}/><span>Ask Geni</span><kbd>Alt G</kbd></button>
 <nav aria-label="Main">{nav}</nav>
 <div className="session-tree grow scroller">
 <button className={'compact-sessions navitem '+(v.page==='agents'?'chosen':'')} aria-label="Browse sessions" title="Browse sessions · Alt+3" onClick={()=>go('agents')}><I n="terminal"/></button>
 <div className="row"><button className="sectionCap grow" aria-label="Browse sessions" title="Browse sessions · Alt+3" onClick={()=>go('agents')}>Sessions<I n="right" s={13}/></button>
 <Btn icon="usage" label="Agent usage" onClick={()=>show('usage')}/><Btn icon="plus" label="New session" onClick={()=>show('newSession')}/></div>
 {['pc','vps'].map(id=>{
 const h=hosts[id],sessions=s.sessions.filter(x=>x.host===id)
 return <section key={id}>
 <div className="row tree-machine"><button className="grow" aria-expanded={!collapsed[id]} onClick={()=>set({...collapsed,[id]:!collapsed[id]})}><I n={collapsed[id]?'right':'chevron'} s={13}/><I n={h.icon} s={15}/>{h.name}<Dot color={s.live[id]?'teal':'grey'}/></button>
 <Btn icon="sliders" label={h.name+' device settings'} size={14} onClick={()=>show('settings',{tab:'devices',host:id})}/></div>
 {!collapsed[id]&&sessions.map(x=>{
 const state=s.tasks.find(t=>t.id===x.taskId)?.status||'idle'
 return <button key={x.id} aria-current={v.page==='agents'&&v.agentId===x.id?'page':undefined} className={'tree-session '+(v.page==='agents'&&v.agentId===x.id?'selected':'')} title={x.project+' · '+x.tool+' · '+accounts[x.account].name+' · '+states[state]} onClick={()=>go('agents',x.id)}>
 <Status iconOnly value={state}/><span className="ellipsis grow">{x.title}</span><ToolMark name={x.tool} s={14}/></button>
 })}
 </section>
 })}
 </div>
 <button className="navitem new-shell" title="New terminal" onClick={()=>show('newSession',{plain:true})}><I n="plus"/><span>New terminal</span></button>
 <button className="persona" onClick={()=>show('settings')} aria-label="Settings and connections" title="Settings and connections"><Avatar who="alex" size={28}/><span>Alex Morgan</span><I n="settings" s={16}/></button>
 </aside>
}
