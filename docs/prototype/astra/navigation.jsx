import React,{useState} from 'react'
import {appointments,pages,primaryPages} from './model'
import {Explorer} from './explorer'
import {attention,mailGroup} from './attention'
import {deliveryAlerts} from './terminal-talk.js'
import {pendingRequests} from './app-requests.js'
import {art,Btn,Seg,Choice,Avatar,I,Orb,Dot,keyName,useDesk} from './ui'

export const scenarios=[['local','One computer'],['daily','Paired devices'],['failed','Failed release check'],['setup','First launch'],['expired','Access expired'],['missing','Missing MCP tool'],['offline','Remote computer offline']]
export const steps=[
 ['setup','First launch','Manual setup','Set up agents in one request.','Ask “Open Claude and ChatGPT for Work”.'],
 ['today','Today','Separate updates','Let Geni follow a goal.','Watch the Friday checks or ask Geni to create a team.'],
 ['tasks','Tasks','One mixed list','Keep tasks, suggestions and schedules separate.','Accept a suggestion or turn a scheduled report into a task.'],
 ['inbox','Inbox','Copying test results','Draft a reply using live agent progress.','Open Maya’s Friday question and wait for the last check.'],
 ['meetings','Calendar','Comparing calendars','Find a free slot across accounts.','Find a time with Maya and Leo.'],
 ['agents','Terminal','Lost sessions','Keep your agents in view.','Type % to find agents, folders and profiles.'],
 ['rooms','Teams','Relaying messages by hand','Give agents a place to work together.','Describe a team, review its roles and give the lead one goal.'],
 ['devices','Devices','Unclear dependencies','Start on one computer.','Rename a device or add another.'],
 ['phone','Phone','Duplicate requests','One answer updates both screens.','Answer on the phone and watch the desktop.']
]
export const slug=key=>({agents:'terminal',meetings:'calendar',setup:'start',rooms:'teams'}[key]||key)
export function PreviewBar({step,jump,layout,setLayout,mode,reset,theme,setTheme,guide,setGuide,setFull,openCases}){
 const [expanded,setExpanded]=useState(false)
 const [,,before,why,trial]=steps.find(([id])=>id===step)||steps[1]
 const tryIt=step==='today'&&mode==='failed'?'Choose Plan a fix, then start the reviewed plan.':step==='inbox'&&['expired','missing'].includes(mode)?'Check the calendar in Maya’s launch review.':step==='agents'&&mode==='offline'?'Reconnect the offline computer in Devices.':layout==='phone'&&step==='agents'?'Try pwd in a shared terminal.':layout==='phone'&&step==='phone'?'Answer the waiting agent.':layout==='phone'&&step==='setup'?'Review the plan or open the terminal.':trial
 const index=steps.findIndex(([k])=>k===step)
 const views=[['desk','Desktop','monitor'],['both','Both','both'],['phone','Phone','phone']]
 return <header className={'previewbar'+(expanded?' options-open':'')}>
 <div className="mini-tour row">
  <span className="signature">Astra</span>
  {guide?<Btn kind="quiet" icon="left" onClick={()=>setGuide(false)}>Design</Btn>:<Choice small label="Walkthrough step" options={steps} value={step} set={key=>{setExpanded(false);jump(key)}}/>}
  <span className="grow"/>
  <Btn label="Cases" icon="tasks" onClick={()=>{setExpanded(false);openCases()}}/>
 {!guide&&<Btn label="Research" icon="book" onClick={()=>{setExpanded(false);setGuide(true)}}/>}
  <Btn label="Preview options" icon="sliders" aria-expanded={expanded} onClick={()=>setExpanded(!expanded)}/>
  {!guide&&<Btn label="Hide preview controls" icon="expand" onClick={()=>{setExpanded(false);setFull(true)}}/>}
 </div>
 <div className="preview-line row">
 <div className="signature"><span className="astraGlyph" aria-hidden="true"><svg width="22" height="22" viewBox="0 0 24 24"><path fill="currentColor" d="M12 0Q12.8 11.1 24 12Q12.8 12.9 12 24Q11.2 12.9 0 12Q11.2 11.1 12 0Z"/><circle cx="19.5" cy="4.5" r="1.5" fill="currentColor"/></svg></span>Astra</div>
 <Seg className="design-toggle" options={[['design','Design'],['cases','Cases'],['research','Research']]} label="Prototype sections" value={guide?'research':'design'} set={key=>key==='cases'?openCases():setGuide(key==='research')}/>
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
export function WindowBar({full,setFull,hide}){
 const {s,show,geni,toggleGeni,dialog}=useDesk()
 const live=s.call?.device==='desk'
 const toggleSize=()=>setFull(!full)
 const controls=[
  ['Minimize',()=>hide('minimized'),'M1 6.5h10'],
  full?['Restore down',toggleSize,'M3.5 3.5v-2h7v7h-2 M1.5 3.5h7v7h-7z']:['Maximize',toggleSize,'M1.5 1.5h9v9h-9z'],
  ['Close',()=>hide('closed'),'M1.5 1.5l9 9m0-9-9 9']
 ]
 return <header className="window-bar" inert={dialog?true:undefined} onDoubleClick={e=>{if(!e.target.closest('button'))toggleSize()}}>
 <div className="window-brand"><img src={art.icon} alt="" draggable={false}/><strong>Togle</strong></div>
 <div className="workspace-actions">
 <button type="button" className="jump" aria-label="Search and commands" title={'Jump to… · '+keyName+' K'} onClick={()=>show('palette')}>
 <I n="search" s={15}/><span>Jump to…</span><kbd>{keyName} K</kbd></button>
 <button type="button" className="open-geni" title={live?'Meeting in progress · Alt+G':'Ask Geni · Alt+G'} aria-label="Ask Geni" aria-expanded={geni} onClick={toggleGeni}>
 <Orb s={21}/><span>Ask Geni</span>{live&&<Dot color={s.call.paused==null?'teal':'grey'}/>}</button>
 </div>
 <div className="window-controls" role="group" aria-label="Window controls">
 {controls.map(([label,action,path])=><button type="button" key={label} title={label} aria-label={label} onClick={action}>
 <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" aria-hidden="true"><path d={path}/></svg></button>)}
 </div>
 </header>
}
export function Navigation(){
 const {device,s,v,go,show,narrow,panel,small}=useDesk()
 const total=attention(s,device).length+pendingRequests(s).length+deliveryAlerts(s,device).length
 const next=appointments(s).find(e=>!e.day&&e.at>=(s.previewTime||555))
 const mail=s.inbox.filter(m=>mailGroup(s,m,device)==='Your turn').length
 const nav=primaryPages(narrow).map(([id,name,icon])=><button key={id} title={name+' · Alt+'+(pages.findIndex(p=>p[0]===id)+1)} className={'navitem '+(id===v.page?'chosen':'')} aria-label={name} aria-current={id===v.page?'page':undefined} onClick={()=>go(id)}>
  <I n={icon} s={narrow?20:17}/><span>{name}</span>{id==='today'&&total>0&&<b className="count tasks">{total}</b>}
  {!narrow&&id==='inbox'&&mail>0&&<small>{mail} to answer</small>}
  {!narrow&&id==='meetings'&&next&&<small>In {next.at-(s.previewTime||555)} min</small>}
 </button>)
 if(narrow)return <nav className="phone-nav" aria-label="Main">{nav}</nav>
 return <aside className="rail">
 <nav aria-label="Main">{nav}</nav>
 <div className="session-tree grow scroller">
 <button className={'compact-sessions navitem '+(v.page==='agents'?'chosen':'')} aria-label="Browse sessions" title="Browse sessions · Alt+3" onClick={()=>go('agents')}><I n="terminal"/></button>
 <div className="row"><button className="sectionCap grow" aria-label="Browse sessions" title="Browse sessions · Alt+3" onClick={()=>go('agents')}>Sessions<I n="right" s={13}/></button>
 <Btn icon="usage" label="Agent usage" onClick={()=>show('usage')}/><Btn icon="plus" label="New session" onClick={()=>show('newSession')}/></div>
 <Explorer compact/>
 </div>
 {small&&!(panel&&v.page==='agents')&&<button className="navitem compact-create" title="New session" aria-label="New session" onClick={()=>show('newSession')}><I n="plus"/></button>}
 <button className="persona" onClick={()=>show('settings')} aria-label="Settings and connections" title="Settings and connections"><Avatar who="alex" size={28}/><span>Alex Morgan</span><I n="settings" s={16}/></button>
 </aside>
}
