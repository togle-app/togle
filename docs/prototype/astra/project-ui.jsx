import React,{useState} from 'react'
import {accounts,canWrite} from './model'
import {folderKey,fullPath} from './projects'
import {sessionVisible} from './session-state.js'
import {useDesk,Btn,Modal,I} from './ui'

export function Starters({project}){
 const {s,device,show}=useDesk()
 const {host,folder}=project
 const allowed=canWrite(s,host,device)
 return <div className="starters" role="group" aria-label={'Start in '+folder}>
 {[['terminal','New terminal'],['bot','New agent']].map(([icon,name])=>{
  const label=name+' in '+folder+' on '+s.devices[host].name
  return <button key={icon} title={allowed?label:'Offline or terminal input is off'} aria-label={label} disabled={!allowed} onClick={()=>show('newSession',{project,plain:icon==='terminal'})}><I n={icon} s={16}/></button>
 })}
 </div>
}
export function ProjectPicker({host,folder}){
 const {s,pins,setPins,device,close,notify}=useDesk()
 const [text,setText]=useState('')
 const [account,setAccount]=useState('work')
 const mine=pins.filter(p=>p.host===host)
 const visible=s.sessions.filter(x=>x.host===host&&sessionVisible(s,device,x))
 const recent=[...new Set(visible.map(x=>x.project))]
 const known=value=>mine.some(p=>folderKey(p)===folderKey({host,folder:value}))
 const available=recent.filter(value=>!known(value))
 const allowed=canWrite(s,host,device)
 function pin(value,id){
  if(!allowed||!value.trim()||known(value))return
  const project={host,folder:value.trim(),account:id}
  setPins(old=>[...old,project]);setText('')
 }
 function remove(p){
  setPins(old=>old.filter(other=>folderKey(other)!==folderKey(p)))
  notify('Folder unpinned. Open sessions keep running.')
 }
 return <Modal title={'Folders on '+s.devices[host].name} close={close} className="project-picker" footer={<Btn kind="primary" onClick={close}>Done</Btn>}>
 <div className="rows">
 <p>Pin a folder for quick access to a new terminal or agent.</p>
 {!allowed&&<p className="warning">Reconnect this device or allow terminal control to launch a session.</p>}
 {mine.map(p=><div key={folderKey(p)} className={'folder-entry '+(folder===p.folder?'selected':'')}>
 <div className="row"><I n="folder"/><b className="grow ellipsis" title={fullPath(host,p.folder)}>{fullPath(host,p.folder)}</b><Btn icon="smallX" label={'Unpin '+p.folder} disabled={!allowed} onClick={()=>remove(p)}/></div>
 <div className="row wrap"><select aria-label={'Account for '+p.folder} value={p.account} disabled={!allowed} onChange={e=>{const account=e.target.value;setPins(old=>old.map(o=>folderKey(o)===folderKey(p)?{...o,account}:o))}}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name}</option>)}</select>
 <span className="grow"/><Starters project={p}/></div>
 </div>)}
 {available.length>0&&<div><h3>Recent folders</h3>{available.map(name=>{
 const source=visible.find(x=>x.project===name)
 return <button className="g-result" key={name} disabled={!allowed} onClick={()=>pin(name,source.account)} aria-label={'Pin '+name}><I n="pin"/><span className="grow ellipsis">{fullPath(host,name)}</span><small>Pin</small></button>
 })}</div>}
 <div><h3>Pin another folder</h3>
 <div className="row pin-input"><input aria-label="Folder path" value={text} disabled={!allowed} placeholder={s.devices[host].path+'my-project'} onChange={e=>setText(e.target.value)} onKeyDown={e=>{if(e.key==='Enter')pin(text,account)}}/>
 <select aria-label="Folder account" value={account} onChange={e=>setAccount(e.target.value)}>{Object.values(accounts).map(a=><option value={a.id} key={a.id}>{a.name}</option>)}</select>
 <Btn kind="soft" disabled={!allowed||!text.trim()||known(text.trim())} onClick={()=>pin(text,account)}>Pin</Btn></div>
 <small>{text.trim()&&known(text.trim())?'Already pinned on this computer.':'Demo paths only. Folder shortcuts are saved in this browser.'}</small></div>
 </div></Modal>
}
