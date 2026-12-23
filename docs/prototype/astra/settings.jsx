import React,{useState} from 'react'
import {hosts,visible,profilesFor,uid,accounts} from './model'
import {AgentSettings} from './agents'
import {sections,findSections} from './preferences'
import {useDesk,Modal,I,Btn,Dot,Toggle,Seg,Avatar,ToolMark,Badge,Field,Orb} from './ui'
import {usePreferences,Row,Switch,Pick,General,Account,Assistant,TerminalSettings,Voice,Keys,Updates} from './settings-pages'

const views={general:General,account:Account,accounts:AgentSettings,devices:Access,geni:Assistant,profiles:Profiles,terminal:TerminalSettings,usage:Usage,voice:Voice,keys:Keys,updates:Updates}
export function Settings({tab,host}){
 const {close,narrow,device}=useDesk()
 const [target,targetHost]=useState(host)
 const [page,choose]=useState(tab||(!narrow?'general':''))
 const [query,search]=useState('')
 const [index,setIndex]=useState(narrow&&!tab)
 const title=p=>device==='phone'&&p.id==='voice'?'Voice':p.name
 const list=findSections(query)
 const selection=sections.find(p=>p.id===page)||sections[0]
 const View=views[selection.id]
 const open=(id,host)=>{if(host)targetHost(host);choose(id);search('');setIndex(false)}
 const mobileList=narrow&&index
 return <Modal title="Settings" close={close} className="settings-dialog" wide>
 <div className="preferences">
 {(!narrow||mobileList)&&<aside className="prefs-menu">
 <label className="inline-search"><I n="search" s={15}/><input type="search" aria-label="Search settings" placeholder="Search settings" value={query} onChange={e=>search(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&list.length)open(list[0].id)}}/></label>
 <nav className="scroller grow" aria-label="Settings sections">
 {list.map(p=><button type="button" className={'pref-link '+(!query&&['devices','voice'].includes(p.id)?'divider':'')} aria-current={selection.id===p.id&&!mobileList?'page':undefined} key={p.id} onClick={()=>open(p.id)}>
 {p.id==='geni'?<Orb s={18}/>:<I n={p.icon} s={16}/>}<span className="grow">{title(p)}</span>{narrow&&<I n="right" s={14}/>}</button>)}
 {!list.length&&<p>No matching settings</p>}</nav>
 <small>Offline preview · Sample data</small></aside>}
 {!mobileList&&<section className="prefs-content" key={selection.id} aria-label={title(selection)}>
 <div className="prefs-head row">{narrow&&<Btn icon="back" label="All settings" onClick={()=>setIndex(true)}/>}<h2 className="grow">{title(selection)}</h2>
 {narrow&&<small>Preview</small>}</div>
 <div className="scroller grow prefs-body"><View open={open} host={target}/></div></section>}
 </div></Modal>
}

function Access({host}){
 const {s,device,change,show,go,notify,pins}=useDesk()
 const [selected,select]=useState(host||'pc')
 const [step,preview]=useState('')
 const h=hosts[selected],phone=selected==='phone',grants=s.grants[selected]
 const locked=device==='phone'
 function grant(key,value){
  if(locked)return
  change(d=>{
   d.grants[selected][key]=value
   if(key==='tasks'&&!value)d.grants[selected].terminal=false
   if(!d.grants[selected].terminal)d.grants[selected].yolo=false
  })
 }
 return <div className="settings-rows">
 <div className="device-select">{Object.entries(hosts).map(([id,h])=><button className={id===selected?'chosen':''} key={id} aria-pressed={selected===id} onClick={()=>{select(id);preview('')}}><I n={h.icon} s={19}/><b>{h.name}</b><small><Dot color={s.live[id]?'teal':'grey'}/>{s.live[id]?'Online':'Offline'}</small></button>)}</div>
 <div className="block">
 <Row title={h.name} note={h.os}><Btn kind="outline" onClick={()=>{change(d=>{d.live[selected]=!d.live[selected]});notify(s.live[selected]?'Offline in preview':'Reconnected in preview')}}>{s.live[selected]?'Simulate offline':'Reconnect'}</Btn></Row>
 {!phone&&<Row title="Pinned folders" note={pins.filter(p=>p.host===selected).map(p=>p.folder).join(', ')||'None pinned'}><Btn kind="text" onClick={()=>show('folders',{host:selected})}>Manage</Btn></Row>}
 {!phone&&visible(s,device,selected)&&<Row title="Terminal groups" note="Open sessions stay on this computer."><Btn kind="text" onClick={()=>go('agents',null,{host:selected,agentQuery:'',agentFilter:'all'})}>View sessions</Btn></Row>}
 </div>
 <div><h3>{phone?'Pixel 9':'Pixel 9 on '+h.name}</h3>
 {locked&&<p>Change phone access on the managing computer.</p>}</div>
 {phone?<div className="block">
 {['pc','vps'].map(id=><Row key={id} title={hosts[id].name} note={!s.grants[id].tasks?'No access':s.grants[id].terminal?'Chat, tasks and terminal input':'Chat, tasks and terminal viewing'}><Btn kind="text" onClick={()=>select(id)}>Manage</Btn></Row>)}
 </div>:<div className="block">
 <Switch title="Allow Geni on phone" note={'Share the conversation on '+h.name+'.'} value={s.assistants[selected].phoneAccess} disabled={locked} set={v=>change(d=>{d.assistants[selected].phoneAccess=v})}/>
 <Switch label="Share tasks with phone" title="Share tasks and chat" note="Includes viewing the terminal and its output." value={grants.tasks} disabled={locked} set={v=>grant('tasks',v)}/>
 <Switch title="Allow phone terminal input" note="Type from either device. Drafts stay on each device." value={grants.terminal} disabled={locked||!grants.tasks} set={v=>grant('terminal',v)}/>
 <Switch title="Allow YOLO on phone" note="Allow the phone to request skipping agent confirmations." value={!!grants.yolo} disabled={locked||!grants.terminal} set={v=>grant('yolo',v)}/>
 </div>}
 {!locked&&<div className="block">
 <Row title="Pair a device" note="Review access on this computer before approving."><Btn kind="soft" onClick={()=>preview('pair')}>Add device</Btn></Row>
 <Row title="Device recovery"><Btn kind="text" onClick={()=>preview('recover')}>Recovery options</Btn></Row>
 {selected!=='pc'&&<Row title={'Remove '+h.name}><Btn kind="text" onClick={()=>preview('remove')}>Review</Btn></Row>}
 {step&&<div className="reviewbox rows" role="status">
 <b>{step==='pair'?'Pairing invitation':step==='recover'?'Recover your devices':'Disconnect '+h.name+'?'}</b>
 <p>{step==='pair'?'Sign in on the other device, open Devices and enter the invitation. Match the codes and approve here. Access starts off.':step==='recover'?'Save the recovery key on your managing computer. Use it to replace that computer, then approve the devices you trust again.':'Removing this device ends its shared access. Its local sessions and files stay on it.'}</p>
 <small>Preview only. No pairing codes or keys are issued and no device is removed.</small>
 <Btn kind="soft" onClick={()=>preview('')}>Done</Btn></div>}
 </div>}
 </div>
}
function Profiles({host,open}){
 const {s,device,change}=useDesk()
 const list=['pc','vps'].filter(id=>visible(s,device,id))
 const [computer,choose]=useState(host)
 const selected=list.includes(computer)?computer:list[0]
 const [draft,edit]=useState(null)
 const locked=device==='phone'||!s.live[selected]
 const profiles=s.profiles.filter(p=>p.host===selected)
 const duplicates=draft&&profiles.some(p=>p.id!==draft.id&&(p.label||p.id).toLowerCase()===draft.label.trim().toLowerCase())
 function save(){
  if(locked||!draft.label.trim()||duplicates)return
  const item={...draft,label:draft.label.trim(),host:selected,id:draft.id||'profile-'+uid()}
  change(d=>{
   if(draft.id)Object.assign(d.profiles.find(p=>p.id===draft.id),item)
   else d.profiles.push(item)
  })
  edit(null)
 }
 if(!selected)return <p>No computer is sharing its profiles here.</p>
 return <div className="settings-rows">
 <Seg label="Profile computer" options={list.map(id=>[id,hosts[id].name,hosts[id].icon])} value={selected} set={id=>{choose(id);edit(null)}} className="fill"/>
 {locked&&<p>{device==='phone'?'Manage profiles from the desktop.':'Reconnect the computer to edit its profiles.'}</p>}
 {draft?<div className="block rows">
 <h3>{draft.id?'Edit profile':'Add agent profile'}</h3>
 {!draft.id&&<><Pick title="Agent" value={draft.tool} options={['Codex','Claude Code','Antigravity','Custom CLI']} set={tool=>edit({...draft,tool})}/>
 <Pick title="Account" value={draft.account} options={[['work','Work'],['personal','Personal']]} set={account=>edit({...draft,account})}/></>}
 <Field title="Profile name"><input aria-label="Profile name" placeholder="e.g. Work 2" value={draft.label} maxLength={45} onChange={e=>edit({...draft,label:e.target.value})}/></Field>
 {draft.tool==='Custom CLI'&&<Field title="Launch command"><input aria-label="Launch command" placeholder="my-agent" value={draft.command||''} onChange={e=>edit({...draft,command:e.target.value})}/></Field>}
 {duplicates?<p className="warning">That name is already in use.</p>:<small>Sample profile only. Real sign-in and commands stay on the computer.</small>}
 <div className="row"><Btn onClick={()=>edit(null)}>Cancel</Btn><Btn kind="primary" onClick={save} disabled={locked||!draft.label.trim()||duplicates||draft.tool==='Custom CLI'&&!draft.command?.trim()}>{draft.id?'Save profile':'Add profile'}</Btn></div></div>:<>
 {Object.entries(accounts).map(([id,a])=>{
 const options=profilesFor(selected,id,s)
 const key=selected+':'+id
 return <div key={id}><div className="row pref-title"><h3 className="grow">{a.name}</h3>
 {options.length>1&&<Pick compact title={'Default '+a.name+' profile'} options={options.map(p=>[p.id,p.label||p.id])} value={options[0].id} disabled={locked} set={value=>change(d=>{d.prefs.shared.preferred[key]=value})}/>}</div>
 <div className="block">{profiles.filter(p=>p.account===id).map(p=><Row key={p.id} mark={<ToolMark name={p.tool} s={18}/>} title={p.label||p.id} note={p.tool+(p.hidden?' · Removed from launcher':p.id===options[0]?.id?' · Default':'')}>
 {!p.hidden&&<Btn icon="pencil" label={'Edit '+(p.label||p.id)} disabled={locked} onClick={()=>edit({...p,label:p.label||p.id})}/>}
 <Btn kind="text" label={(p.hidden?'Restore ':'Remove ')+(p.label||p.id)} disabled={locked} onClick={()=>change(d=>{d.profiles.find(item=>item.id===p.id).hidden=!p.hidden})}>{p.hidden?'Restore':'Remove'}</Btn>
 </Row>)}</div></div>
 })}
 <Btn kind="soft" icon="plus" disabled={locked} onClick={()=>edit({tool:'Codex',label:'',account:'work'})}>Add agent profile</Btn>
 <small>Changes apply to future launches. Open terminals and <button className="prefs-inline" onClick={()=>open('accounts')}>connected tools</button> keep their profiles.</small></>}
 </div>
}

function Usage(){
 const {shared,saveShared}=usePreferences()
 const {s,device}=useDesk()
 const [filter,set]=useState('all')
 const rows=[{id:'codex',name:'Codex',account:'work',limit:42,pc:81000,vps:45000,reset:'Resets in 3 days'},{id:'claude',name:'Claude Code',account:'work',limit:61,pc:63300,vps:33500,reset:'Resets in 2 days'},{id:'home',name:'Codex',account:'personal',limit:14,pc:14600,vps:0,reset:'Resets in 5 days'}]
 const list=['pc','vps'].filter(k=>visible(s,device,k))
 const sum=r=>list.reduce((a,id)=>filter==='all'||filter===id?a+r[id]:a,0)
 const nice=n=>n.toLocaleString('en-US')
 return <div className="rows"><Seg label="Usage devices" value={filter} set={set} options={[['all','All devices'],...list.map(id=>[id,hosts[id].name])]} className="fill"/>
 <div><small>Last 7 days · Sample usage</small><h1>{nice(rows.reduce((a,r)=>a+sum(r),0))} tokens</h1><p>Usage adds up by device. Each verified account’s limit appears once, even when both computers use it.</p></div>
 {rows.filter(r=>sum(r)>0).map(r=><section className="block usage" key={r.id}>
 <div className="row"><ToolMark name={r.name} s={18}/><b>{r.name}</b><Badge id={r.account} short/><span className="grow"/><b>{nice(sum(r))}</b></div>
 <div className="limit"><i style={{width:r.limit+'%'}}/></div>
 <div className="row meta"><span>{r.limit}% of account limit</span><span className="grow"/>{r.reset}</div>
 <div className="row wrap breakdown">{list.filter(id=>(filter==='all'||filter===id)&&r[id]).map(id=><span className="inline" key={id}><I n={hosts[id].icon} s={14}/>{hosts[id].name} · {nice(r[id])}</span>)}</div>
 </section>)}
 {!list.length&&<p>No device is sharing projects.</p>}
 <div className="block"><Pick title="Keep in reserve" note="Set aside capacity for your own work." value={String(shared.reserve)} options={[0,10,20,30,40,50].map(n=>[String(n),n+'%'])} set={v=>saveShared('reserve',Number(v))}/></div>
 </div>
}
