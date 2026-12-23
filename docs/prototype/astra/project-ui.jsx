import React,{useState} from 'react'
import {accounts,hosts,uid} from './model'
import {canLaunch,folderKey,fullPath,openProject} from './projects'
import {useDesk,Btn,Modal,I,ToolMark} from './ui'

export function Starters({project}){
 const {s,device,change,go}=useDesk()
 const {host,folder,account}=project
 const allowed=canLaunch(s,host,device)
 function launch(tool){
  if(!allowed)return
  const id=uid()
  change(d=>openProject(d,project,tool,device,id))
  go('agents',id,{focusPrompt:id})
 }
 return <div className="starters" role="group" aria-label={'Start in '+folder}>
 {['shell','Codex','Claude Code'].map(tool=>{
  const title='Start '+(tool==='shell'?hosts[host].shell:tool)+' in '+folder+' on '+hosts[host].name+' · '+accounts[account].name
  return <button key={tool} type="button" title={allowed?title:'Offline or terminal control is off'} aria-label={title} disabled={!allowed} onClick={()=>launch(tool)}><ToolMark name={tool} s={15}/></button>
 })}
 </div>
}
export function ProjectPicker({host,folder}){
 const {s,pins,setPins,device,close,show,notify}=useDesk()
 const [text,setText]=useState('')
 const [account,setAccount]=useState('work')
 const mine=pins.filter(p=>p.host===host)
 const recent=[...new Set(s.sessions.filter(x=>x.host===host).map(x=>x.project))]
 const known=value=>mine.some(p=>folderKey(p)===folderKey({host,folder:value}))
 const available=recent.filter(value=>!known(value))
 const allowed=canLaunch(s,host,device)
 function pin(value,id){
  if(!allowed||!value.trim()||known(value))return
  const project={host,folder:value.trim(),account:id}
  setPins(old=>[...old,project]);setText('')
 }
 function remove(p){
  setPins(old=>old.filter(other=>folderKey(other)!==folderKey(p)))
  notify('Folder unpinned. Open sessions keep running.')
 }
 return <Modal title={'Folders on '+hosts[host].name} close={close} className="project-picker" footer={<Btn kind="primary" onClick={close}>Done</Btn>}>
 <div className="rows">
 <p>Start a terminal group with the shell icon, or choose Codex or Claude Code as the master agent.</p>
 {!allowed&&<p className="warning">Reconnect this device or allow terminal control to launch a session.</p>}
 {mine.map(p=><div key={folderKey(p)} className={'folder-entry '+(folder===p.folder?'selected':'')}>
 <div className="row"><I n="folder"/><b className="grow ellipsis" title={fullPath(host,p.folder)}>{fullPath(host,p.folder)}</b><Btn icon="smallX" label={'Unpin '+p.folder} disabled={!allowed} onClick={()=>remove(p)}/></div>
 <div className="row wrap"><select aria-label={'Account for '+p.folder} value={p.account} disabled={!allowed} onChange={e=>{const account=e.target.value;setPins(old=>old.map(o=>folderKey(o)===folderKey(p)?{...o,account}:o))}}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name}</option>)}</select>
 <span className="grow"/><Starters project={p}/><Btn icon="sliders" label={'More launch options for '+p.folder} onClick={()=>show('newSession',{host,project:p})}/></div>
 </div>)}
 {available.length>0&&<div><h3>Recent folders</h3>{available.map(name=>{
 const source=s.sessions.find(x=>x.host===host&&x.project===name)
 return <button className="g-result" key={name} disabled={!allowed} onClick={()=>pin(name,source.account)} aria-label={'Pin '+name}><I n="pin"/><span className="grow ellipsis">{fullPath(host,name)}</span><small>Pin</small></button>
 })}</div>}
 <div><h3>Pin another folder</h3>
 <div className="row pin-input"><input aria-label="Folder path" value={text} disabled={!allowed} placeholder={hosts[host].path+'my-project'} onChange={e=>setText(e.target.value)} onKeyDown={e=>{if(e.key==='Enter')pin(text,account)}}/>
 <select aria-label="Folder account" value={account} onChange={e=>setAccount(e.target.value)}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name}</option>)}</select>
 <Btn kind="soft" disabled={!allowed||!text.trim()||known(text.trim())} onClick={()=>pin(text,account)}>Pin</Btn></div>
 <small>{text.trim()&&known(text.trim())?'Already pinned on this computer.':'Demo paths only. Folder shortcuts are saved in this browser.'}</small></div>
 </div></Modal>
}
