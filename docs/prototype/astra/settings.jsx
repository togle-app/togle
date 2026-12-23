import React,{useState} from 'react'
import {accounts,hosts,stopSession,visible} from './model'
import {Provider} from './setup'
import {useDesk,Modal,I,Btn,Dot,Toggle,Seg,Avatar,ToolMark,Badge} from './ui'
export function Settings({tab='accounts',host}){
 const {s,device,close,change,show,go,ask,notify,theme,setTheme}=useDesk()
 const [part,set]=useState(tab),[selected,setSelected]=useState(host||'pc')
 const [confirm,setConfirm]=useState(null)
 function drop(){
  const {id,feature}=confirm
  change(d=>{
   d.access[id][feature]=false
   if(feature==='cal'){
    if(id==='work')d.expired=false
    if(d.call&&d.events.some(e=>e.id===d.call.id&&e.account===id))d.call=null
   }
   d.routines.forEach(r=>{if(!r.host&&r.account===id)r.active=false})
  });notify(accounts[id].name+' '+(feature==='mail'?'email':'calendar')+' disconnected')
  setConfirm(null)
 }
 if(confirm)return <Modal title="Disconnect this source?" close={()=>setConfirm(null)} footer={<><Btn onClick={()=>setConfirm(null)}>Cancel</Btn><Btn kind="danger" onClick={drop}>Disconnect</Btn></>}>
 <p>This hides {accounts[confirm.id].name} {confirm.feature==='mail'?'messages':'events'} and pauses this account’s briefing on both devices. Existing tasks stay in place.</p><p>Your original account and agent sign-ins won’t change.</p></Modal>
 const h=hosts[selected]
 const grants=s.grants[selected]
 const changePermission=(key,on)=>change(d=>{
  d.grants[selected][key]=on
  if(key==='tasks'&&!on)d.grants[selected].terminal=false
  if(!on)stopSession(d,selected)
 })
 return <Modal title="Settings" close={close} className="settings-dialog">
 <Seg options={[['accounts','Connections'],['devices','Devices'],['general','General']]} label="Settings page" value={part} set={set} className="fill"/>
 {part==='accounts'?<div className="settings-rows">
 <div><h3>Inbox & calendar</h3><p>These accounts follow you across paired devices. Each has its own permissions and sending address.</p></div>
 {Object.keys(accounts).map(id=><div className="block" key={id}><div className="row identity"><Provider id={id}/><div className="grow"><b>{accounts[id].name} · {accounts[id].provider}</b><small>{accounts[id].address}</small></div></div>
 {['mail','cal'].map(kind=>{
  const active=s.access[id][kind],expired=s.expired&&id==='work'&&kind==='cal'
  const label=kind==='mail'?'Inbox':'Calendar'
  return <div className="setting-row" key={kind}><I n={kind==='mail'?'mail':'calendar2'}/><div className="grow"><b>{label}</b><small>{active?'Read access':expired?'Sign-in expired':'Not connected'}</small></div>
  <Btn kind={active?'quiet':'soft'} label={(active?'Disconnect ':expired?'Reconnect ':'Connect ')+accounts[id].name+' '+label} onClick={()=>active?setConfirm({id,feature:kind}):show('consent',{account:id,requested:[kind]})}>{active?'Disconnect':expired?'Reconnect':'Connect'}</Btn></div>
 })}</div>)}
 <Btn kind="soft" icon="geniSpark" onClick={()=>ask('Connect my inbox and calendar',{intent:'connect',feature:'both'})}>Set up with Geni</Btn>
 <p className="note"><I n="lock"/>Mail access is separate from the coding agent you use on each computer.</p>
 </div>:part==='devices'?<div className="settings-rows">
 <div><h3>Paired devices</h3><p>Tasks and terminals run on the computer you choose. A phone can follow work from either computer.</p></div>
 <div className="device-select">{Object.entries(hosts).map(([id,h])=><button className={id===selected?'chosen':''} key={id} onClick={()=>setSelected(id)}><I n={h.icon} s={20}/><b>{h.name}</b><small><Dot color={s.live[id]?'teal':'grey'}/>{s.live[id]?'Online':'Offline'}</small></button>)}</div>
 <div className="block"><div className="row identity"><I n={h.icon} s={20}/><div className="grow"><h3>{h.name}</h3><small>{h.os}</small></div>
 <Btn kind="outline" onClick={()=>{change(d=>{d.live[selected]=!d.live[selected];if(!d.live[selected]){if(selected==='phone'){for(const key of ['pc','vps'])stopSession(d,key)}else stopSession(d,selected)}});notify(s.live[selected]?'Offline in preview':'Reconnected in preview')}}>{s.live[selected]?'Simulate offline':'Reconnect'}</Btn></div>
 {selected!=='phone'?<>
 {device==='phone'&&<div className="note"><I n="lock"/>Change phone access from the desktop.</div>}
 <div className="setting-row"><div className="grow"><b>Share tasks with Pixel 9</b><small>{selected==='vps'?'All shared TSOL projects':'Only the shared project folder'}</small></div><Toggle label="Share tasks with phone" on={grants.tasks} disabled={device==='phone'} onChange={on=>changePermission('tasks',on)}/></div>
 <div className="setting-row"><div className="grow"><b>Allow phone terminal input</b><small>Require an explicit handoff to type.</small></div><Toggle label="Allow phone terminal input" on={grants.terminal} disabled={device==='phone'||!grants.tasks} onChange={on=>changePermission('terminal',on)}/></div>
 </>:<p>Choose Studio PC or TSOL above to review what the phone can see and control.</p>}</div>
 {selected!=='phone'&&visible(s,device,selected)&&<Btn kind="soft" icon="terminal" onClick={()=>go('agents',null,{host:selected,agentQuery:'',agentFilter:'all'})}>View sessions on {h.name}</Btn>}
 <p className="note"><I n="info"/>Going offline keeps the last screen visible and blocks input. Reconnecting never replays keystrokes.</p>
 </div>:<div className="settings-rows"><div><h3>Appearance</h3><p>Choose the look for this preview.</p></div>
 <Seg options={[['dark','Dark','moon'],['light','Light','sun']]} label="Appearance" value={theme} set={setTheme} className="fill"/>
 <div className="block"><button className="setting-row" onClick={()=>show('commands')}><I n="keyboard"/><b className="grow">Keyboard shortcuts</b><I n="right"/></button><button className="setting-row" onClick={()=>show('usage')}><I n="usage"/><b className="grow">Agent usage</b><I n="right"/></button></div>
 <p>Sample workspace · Tuesday, September 15, 2026 · Berlin time</p>
 </div>}
 </Modal>
}
export function Usage(){
 const {close,s,device}=useDesk()
 const [filter,set]=useState('all')
 const rows=[{id:'codex',name:'Codex',account:'work',limit:42,pc:81000,vps:45000,reset:'Resets in 3 days'},{id:'claude',name:'Claude Code',account:'work',limit:61,pc:63300,vps:33500,reset:'Resets in 2 days'},{id:'home',name:'Codex',account:'personal',limit:14,pc:14600,vps:0,reset:'Resets in 5 days'}]
 const list=['pc','vps'].filter(k=>visible(s,device,k))
 const sum=r=>list.reduce((a,id)=>filter==='all'||filter===id?a+r[id]:a,0)
 const nice=n=>n.toLocaleString('en-US')
 return <Modal title="Agent usage" close={close}>
 <div className="rows"><Seg label="Usage devices" value={filter} set={set} options={[['all','All devices'],...list.map(id=>[id,hosts[id].name])]} className="fill"/>
 <div><small>Last 7 days · Sample usage</small><h1>{nice(rows.reduce((a,r)=>a+sum(r),0))} tokens</h1><p>Usage adds up by device. Each verified account’s limit appears once, even when both computers use it.</p></div>
 {rows.filter(r=>sum(r)>0).map(r=><section className="block usage" key={r.id}>
 <div className="row"><ToolMark name={r.name} s={18}/><b>{r.name}</b><Badge id={r.account} short/><span className="grow"/><b>{nice(sum(r))}</b></div>
 <div className="limit"><i style={{width:r.limit+'%'}}/></div>
 <div className="row meta"><span>{r.limit}% of account limit</span><span className="grow"/>{r.reset}</div>
 <div className="row wrap breakdown">{list.filter(id=>(filter==='all'||filter===id)&&r[id]).map(id=><span className="inline" key={id}><I n={hosts[id].icon} s={14}/>{hosts[id].name} · {nice(r[id])}</span>)}</div>
 </section>)}
 {!list.length&&<p>No device is sharing projects.</p>}
 </div></Modal>
}
