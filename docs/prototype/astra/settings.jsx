import {phrase,PairPhone,NetworkExample} from './roadmap-tools.jsx'
import {useSetup} from './app-control.jsx'
import React,{useState} from 'react'
import {changeMembership,phoneMember} from './access.js'
import {serviceReady} from './plans.js'
import {addComputer,computers,deviceList,deviceNameProblem,renameDevice,visible,profilesFor,uid,accounts,setPhoneGrant} from './model'
import {AgentSettings} from './agents'
import {sections,findSections} from './preferences'
import {useDesk,Modal,I,Btn,Dot,Toggle,Seg,Avatar,ToolMark,Badge,Field,Orb} from './ui'
import {usePreferences,Row,Switch,Pick,General,Account,Assistant,TerminalSettings,Voice,Keys,Updates} from './settings-pages'

const views={general:General,account:Account,accounts:AgentSettings,devices:Access,geni:Assistant,profiles:Profiles,terminal:TerminalSettings,usage:Usage,voice:Voice,keys:Keys,updates:Updates}
export function Settings({tab,host,add}){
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
 <div className="scroller grow prefs-body"><View open={open} host={target} add={add}/></div></section>}
 </div></Modal>
}

function DeviceEditor({target,cancel,finish}){
 const {s,device,change}=useDesk()
 const [kind,setKind]=useState('computer')
 const [name,rename]=useState(target?s.devices[target].name:'')
 const [verify,review]=useState(null)
 const phone=!target&&kind==='phone'
 const id=target||(phone?'phone':null)
 const problem=phone&&s.membership.paired?'The preview already has a paired phone. Remove it before pairing another.':deviceNameProblem(s,id,name)
 function save(){
  if(problem)return
  if(target){
   if(change(d=>renameDevice(d,device,target,name)))finish(target)
  }else if(phone){
   const version=s.membership.version
   if(change(d=>!deviceNameProblem(d,'phone',name)&&changeMembership(d,device,'invite',version)&&renameDevice(d,device,'phone',name)))finish('phone')
  }else{
   if(!verify)return review({name,version:s.membership.version})
   const key=change(d=>d.membership.version===verify.version&&d.prefs.shared.signedIn&&verify.name===name&&addComputer(d,device,name))
   if(!key)return
   finish(key)
  }
 }
 if(verify)return <div className="settings-rows device-editor">
  <h3>Approve {verify.name}</h3><p>Compare <b>{phrase(verify.version+1)}</b> with the code on the other computer. Approve only if you started this request.</p>
  <div className="rmp-card"><b>Other computer · Sample screen</b><span>{verify.name} · {phrase(verify.version+1)}</span></div>
  <p>Paired desktops can open this computer’s sessions and type in its terminals. Your phone gets no access. Mail and calendars stay disconnected.</p>
  <div className="row wrap"><Btn kind="outline" onClick={()=>review(null)}>Doesn’t match</Btn><Btn kind="primary" disabled={!!problem||s.membership.version!==verify.version} onClick={save}>Approve computer</Btn></div>
 </div>
 return <div className="settings-rows device-editor">
  <h3>{target?'Rename device':'Add device'}</h3>
  {!target&&!name&&(!s.membership.paired||!Object.values(s.devices).some(d=>d.name==='Work laptop'))&&<div className="rmp-card"><b>Found on your account</b><small>Select a device to review its access.</small>
   <div className="row wrap">{!s.membership.paired&&<Btn icon="phone" kind="soft" onClick={()=>{setKind('phone');rename(s.devices.phone.name)}}>Use my phone</Btn>}
    {!Object.values(s.devices).some(d=>d.name==='Work laptop')&&<Btn icon="monitor" kind="soft" onClick={()=>{setKind('computer');rename('Work laptop')}}>Work laptop</Btn>}</div>
  </div>}
  {!target&&<Seg className="session-choice" label="Device type" options={[['computer','Computer','monitor'],['phone','Phone','phone']]} value={kind} set={mode=>{setKind(mode);rename('')}}/>}
  <p>{target?'This changes the label everywhere in this preview. Sessions and tasks stay on the same device.':phone?'Review the phone on both screens. You choose what to share after pairing.':'Give the computer a name. It starts with its own projects and sessions. Your current work stays here.'}</p>
  <Field title="Device name"><input data-start autoFocus aria-label="Device name" maxLength={36} value={name} placeholder={phone?'For example, Personal phone':'For example, Work laptop'} onChange={e=>rename(e.target.value)} onKeyDown={e=>{if(e.key==='Enter'&&!e.nativeEvent.isComposing)save()}}/></Field>
  {!!problem&&(name||phone&&s.membership.paired)&&<p className="warning" role="alert">{problem}</p>}
  <div className="row wrap"><span className="grow"/><Btn onClick={cancel}>Cancel</Btn><Btn kind="primary" disabled={!!problem} onClick={save}>{target?'Save name':phone?'Review pairing':'Add computer'}</Btn></div>
  <small>Simulated devices only. This preview never connects to real hardware.</small>
 </div>
}

function Access({host,add}){
 const {s,device,change,show,go,notify}=useDesk()
 const [picked,select]=useState(host||'pc')
 const [step,preview]=useState(add?'add':'')
 const devices=deviceList(s)
 const selected=devices.includes(picked)?picked:'pc'
 const h=s.devices[selected],phone=selected==='phone',grants=s.grants[selected]
 const {paired,pending,version}=s.membership
 const manager=device==='desk'&&s.live.pc&&s.prefs.shared.signedIn
 const ready=serviceReady(s)
 const remote=selected!=='pc'&&!ready
 const locked=value=>device==='phone'||!s.prefs.shared.signedIn||!ready&&!value
 const plan=()=>show('plan',{feature:'remote'})
 function pair(action){
  if(action!=='paired'&&!change(d=>changeMembership(d,device,action,version)))return
  preview(action==='cancel'?'rejected':action==='approve'?'paired':action==='remove'?'removed':'')
  select('pc')
 }
 function grant(key,value){
  change(d=>setPhoneGrant(d,device,selected,key,value))
 }
 if(step==='rename'||step==='add'&&manager&&ready)return <DeviceEditor target={step==='rename'?selected:null} cancel={()=>preview('')} finish={id=>{select(id);preview('')}}/>
 return <div className="settings-rows">
 {device==='desk'&&<Row title={devices.length===1?'One computer':devices.length+' devices'} note={!ready&&devices.length>1?'Remote access is paused. Work stays on each computer.':!s.live.pc?'Reconnect the managing computer to add devices.':'Add a computer for more sessions or pair a phone for remote access.'}>
  <Btn kind="soft" disabled={!s.live.pc||pending} icon="plus" onClick={()=>ready?preview('add'):plan()}>Add device</Btn>
 </Row>}
 {pending&&device==='desk'&&<PairPhone key={version} {...{pair,manager,ready}}/>}
 {selected!=='pc'&&ready&&!pending&&s.live[selected]&&device==='desk'&&<NetworkExample id={selected}/>}
 {devices.length>1&&<div className="device-select">{devices.map(id=>{
  const label=id!=='pc'&&!ready?'Access paused':id==='phone'&&!paired?'Pending':s.live[id]?'Online':'Offline'
  return <button className={id===selected?'chosen':''} key={id} aria-pressed={selected===id} onClick={()=>{select(id);preview('')}}><I n={s.devices[id].icon} s={19}/><b>{s.devices[id].name}</b><small><Dot color={label==='Online'?'teal':'grey'}/>{label}</small></button>
 })}</div>}
 <div className="block">
 <Row title={h.name} note={h.os}><div className="row wrap">
  {device==='desk'&&(!phone||paired)&&<Btn kind="text" onClick={()=>preview('rename')}>Rename</Btn>}
  {remote?<Btn kind="outline" onClick={plan}>Remote access</Btn>:<Btn kind="outline" onClick={()=>{change(d=>{d.live[selected]=!d.live[selected]});notify(s.live[selected]?'Offline in preview':'Reconnected in preview')}}>{s.live[selected]?'Simulate offline':'Reconnect'}</Btn>}
 </div></Row>
 {!phone&&visible(s,device,selected)&&<Row title="Terminal groups" note="Open sessions stay on this computer."><Btn kind="text" onClick={()=>go('agents',null,{host:selected,agentQuery:'',agentFilter:'all'})}>View sessions</Btn></Row>}
 </div>
 {paired&&<div><h3>{phone?'Shared computers':'Access for '+s.devices.phone.name}</h3>
 {locked(false)&&<p>{device==='phone'?'Change phone access on the managing computer.':!s.prefs.shared.signedIn?'Sign in on the managing computer to change access.':'Sharing is paused. You can still turn off permissions or remove the phone.'}</p>}</div>}
 {!paired?null:phone?<div className="block">
 {computers(s).map(id=><Row key={id} title={s.devices[id].name} note={!s.grants[id].tasks?'No access':s.grants[id].terminal?'Chat, tasks and terminal input':'Chat, tasks and terminal viewing'}><Btn kind="text" onClick={()=>select(id)}>Manage</Btn></Row>)}
 </div>:<div className="block">
 <Switch title="Allow Geni on phone" note={'Use Geni on '+h.name+'.'} value={s.assistants[selected].phoneAccess} disabled={locked(s.assistants[selected].phoneAccess)} set={v=>grant('geni',v)}/>
 <Switch title="Share Ask Geni history" note="Read, add to and clear saved chat. When off, keep the last six exchanges for 20 minutes." value={grants.history} disabled={locked(grants.history)||!s.assistants[selected].phoneAccess} set={v=>grant('history',v)}/>
 <Switch label="Share tasks with phone" title="Share tasks and chat" note="Includes viewing the terminal and its output." value={grants.tasks} disabled={locked(grants.tasks)} set={v=>grant('tasks',v)}/>
 <Switch title="Allow phone terminal input" note="Type from either device. Drafts stay on each device." value={grants.terminal} disabled={locked(grants.terminal)||!grants.tasks} set={v=>grant('terminal',v)}/>
 <Switch title="Allow automatic tasks" note="Let Geni work through tasks you request from this phone." value={grants.checks} disabled={locked(grants.checks)||!grants.terminal} set={v=>grant('checks',v)}/>
 <Switch title="Allow scheduled jobs" note="Review jobs and control runs on this computer." value={grants.schedule} disabled={locked(grants.schedule)||!grants.terminal} set={v=>grant('schedule',v)}/>
 <Switch title="Share Inbox with phone" note="Email, Slack and Jira summaries from this computer." value={grants.inbox} disabled={locked(grants.inbox)} set={v=>grant('inbox',v)}/>
 <Switch title="Allow Inbox conversations" note="Read threads, use drafts and review replies." value={grants.inboxChat} disabled={locked(grants.inboxChat)||!grants.inbox} set={v=>grant('inboxChat',v)}/>
 <Switch title="Share Calendar with phone" note="Events and shared recaps from this computer." value={grants.calendar} disabled={locked(grants.calendar)} set={v=>grant('calendar',v)}/>
 <Switch title="Allow brief requests" note="New briefs stay private until the owner shares them." value={grants.brief} disabled={locked(grants.brief)||!grants.calendar} set={v=>grant('brief',v)}/>
 <Switch title="Allow background check setup" note="Review one-time or recurring reads of shared services." value={grants.setupChecks} disabled={locked(grants.setupChecks)||(!grants.calendar&&!grants.inbox)} set={v=>grant('setupChecks',v)}/>
 <Switch title="Share agent usage" note="Show token counts and allowance from this computer." value={grants.usage} disabled={locked(grants.usage)} set={v=>grant('usage',v)}/>
 <Switch title="Allow YOLO on phone" note="Allow the phone to request skipping agent confirmations." value={!!grants.yolo} disabled={locked(!!grants.yolo)||!grants.terminal} set={v=>grant('yolo',v)}/>
 </div>}
 {device==='desk'&&!pending&&<div className="block">
  <Row title="Device recovery"><Btn kind="text" onClick={()=>preview('recover')}>Recovery options</Btn></Row>
  {phone&&paired&&<Row title={'Remove '+h.name}><Btn kind="text" disabled={!manager} onClick={()=>preview('remove')}>Review</Btn></Row>}
  {['recover','remove','removed','paired','rejected'].includes(step)&&<div className="reviewbox rows" role="status">
   <b>{{recover:'Recover your devices',remove:'Disconnect '+h.name+'?',removed:'Phone removed',rejected:'Request cancelled',paired:'Phone paired'}[step]}</b>
   <p>{{recover:'On the replacement computer, sign in to the same account and use your saved recovery key. Pair the devices you trust again.',remove:'Removing the phone ends its shared access. Files and running work stay on their computers.',removed:'Use Add device to pair a phone again. Its old permissions cannot be reused.',rejected:'No access was granted.',paired:'Only the access you selected is on. Review it on each computer.'}[step]}</p>
   {step==='remove'&&phone?<div className="row wrap"><Btn kind="outline" onClick={()=>preview('')}>Cancel</Btn><Btn kind="danger" disabled={!manager} onClick={()=>pair('remove')}>Remove phone</Btn></div>:
    <Btn kind="soft" onClick={()=>preview('')}>Done</Btn>}
  </div>}
  <small>Preview only · No accounts, keys or real devices change.</small>
 </div>}
 </div>
}
function Profiles({host,open}){
 const {s,device,change}=useDesk()
 const setup=useSetup()
 const list=computers(s).filter(id=>visible(s,device,id))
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
   if(draft.id)d.profiles.find(p=>p.host===selected&&p.tool===draft.tool&&p.id===draft.id).label=item.label
   else d.profiles.push(item)
  })
  edit(null)
 }
 if(!selected)return <p>No computer is sharing its profiles here.</p>
 return <div className="settings-rows">
 {list.length>1&&<Seg label="Profile computer" options={list.map(id=>[id,s.devices[id].name,s.devices[id].icon])} value={selected} set={id=>{choose(id);edit(null)}} className="fill"/>}
 {!locked&&!draft&&selected==='pc'&&<div className="row"><Btn kind="soft" icon="bot" onClick={()=>setup()}>Set up agents</Btn></div>}
 {locked&&<p>{device==='phone'?'Manage profiles from the desktop.':'Reconnect the computer to edit its profiles.'}</p>}
 {draft?<div className="block rows">
 <h3>{draft.id?'Edit profile':'Add agent profile'}</h3>
 {!draft.id&&<><Pick title="Agent" value={draft.tool} options={['Codex','Claude Code','Antigravity','Grok Build','Hermes','OpenCode','Custom CLI']} set={tool=>edit({...draft,tool})}/>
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
 <div className="block">{profiles.filter(p=>p.account===id).map(p=><Row key={p.id} mark={<ToolMark name={p.tool} s={18}/>} title={p.label||p.id} note={p.tool+(p.hint?' · '+p.hint:'')+(p.hidden?' · Removed from launcher':p.id===options[0]?.id?' · Default':'')}>
 {!p.hidden&&<Btn icon="pencil" label={'Edit '+(p.label||p.id)} disabled={locked} onClick={()=>edit({...p,label:p.label||p.id})}/>}
 <Btn kind="text" label={(p.hidden?'Restore ':'Remove ')+(p.label||p.id)} disabled={locked} onClick={()=>change(d=>{d.profiles.find(item=>item.host===selected&&item.tool===p.tool&&item.id===p.id).hidden=!p.hidden})}>{p.hidden?'Restore':'Remove'}</Btn>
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
 const list=computers(s).filter(k=>device==='desk'?visible(s,device,k):phoneMember(s)&&s.grants[k].usage)
 const selected=list.includes(filter)?filter:'all'
 const codex=list.filter(host=>selected==='all'||selected===host).map(host=>s.checkAllowance?.[host])
  .find(reading=>reading&&s.profiles.some(p=>p.id===reading.profile&&p.account==='work'&&p.tool==='Codex'))
 const rows=[{id:'codex',name:'Codex',account:'work',limit:100-(codex?.remaining??58),pc:81000,vps:45000,reset:codex?.fresh===false?'Previous reading · Refresh required':'Resets in 3 days'},{id:'claude',name:'Claude Code',account:'work',limit:61,pc:63300,vps:33500,reset:'Resets in 2 days'},{id:'home',name:'Codex',account:'personal',limit:14,pc:14600,vps:0,reset:'Resets in 5 days'}]
 const sum=r=>list.reduce((a,id)=>selected==='all'||selected===id?a+(r[id]||0):a,0)
 const nice=n=>n.toLocaleString('en-US')
 return <div className="rows"><Seg label="Usage devices" value={selected} set={set} options={[['all','All devices'],...list.map(id=>[id,s.devices[id].name])]} className="fill"/>
 <div><small>Last 7 days · Sample usage</small><h1>{nice(rows.reduce((a,r)=>a+sum(r),0))} tokens</h1><p>Usage adds up by device. Each verified account’s limit appears once, even when several computers use it.</p></div>
 {rows.filter(r=>sum(r)>0).map(r=><section className="block usage" key={r.id}>
 <div className="row"><ToolMark name={r.name} s={18}/><b>{r.name}</b><Badge id={r.account} short/><span className="grow"/><b>{nice(sum(r))}</b></div>
 <div className="limit"><i style={{width:r.limit+'%'}}/></div>
 <div className="row meta"><span>{r.limit}% of account limit</span><span className="grow"/>{r.reset}</div>
 <div className="row wrap breakdown">{list.filter(id=>(selected==='all'||selected===id)&&r[id]).map(id=><span className="inline" key={id}><I n={s.devices[id].icon} s={14}/>{s.devices[id].name} · {nice(r[id])}</span>)}</div>
 </section>)}
 {!list.length&&<p>No computer is sharing agent usage. Check Share agent usage on the original computer.</p>}
 <div className="block"><Pick title="Keep in reserve" note={device==='phone'?'Set the reserve on the computer.':'Automatic tasks keep at least 10% available.'} disabled={device==='phone'} value={String(shared.reserve)} options={[0,10,20,30,40,50].map(n=>[String(n),n+'%'])} set={v=>saveShared('reserve',Number(v))}/></div>
 </div>
}
