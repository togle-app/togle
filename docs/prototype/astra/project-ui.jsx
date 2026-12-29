import React from 'react'
import {accounts,canWrite,computers,visible} from './model.js'
import {fullPath} from './projects.js'
import {Field,useDesk} from './ui.jsx'

// Choosing a folder belongs to launching a session. No separate saved list.
export function ProjectField({target,options,choose,custom,setCustom}){
 const {s,device}=useDesk()
 const hosts=computers(s).filter(h=>visible(s,device,h))
 return <>
  <Field title="Project folder">
   <select aria-label="Project folder" value={custom?'other':target.key} onChange={e=>choose(e.target.value)}>
    {options.map(p=><option key={p.key} value={p.key}>{hosts.length>1?s.devices[p.host].name+' · ':''}{p.folder} · {accounts[p.account].name}</option>)}
    <option value="other">Another folder…</option>
   </select>
  </Field>
  {custom&&<>
   <div className="row wrap project-fields">
    {hosts.length>1&&<Field title="Computer"><select aria-label="Computer" value={custom.host} onChange={e=>setCustom({...custom,host:e.target.value,folder:''})}>
     {hosts.map(h=><option key={h} value={h} disabled={!canWrite(s,h,device)}>{s.devices[h].name}</option>)}
    </select></Field>}
    <Field title="Account"><select aria-label="Folder account" value={custom.account} onChange={e=>setCustom({...custom,account:e.target.value})}>
     {Object.values(accounts).map(a=><option key={a.id} value={a.id}>{a.name}</option>)}
    </select></Field>
   </div>
   <Field title="Folder path" help={custom.folder.trim()?fullPath(custom.host,custom.folder.trim()):'Use a sample folder on this computer.'}>
    <input autoFocus aria-label="Folder path" value={custom.folder} placeholder={s.devices[custom.host].path+'my-project'} onChange={e=>setCustom({...custom,folder:e.target.value})}/>
   </Field>
  </>}
 </>
}
