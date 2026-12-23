import {hosts,newSession,uid,visible} from './model.js'

export const defaults=[
 {host:'pc',folder:'storefront',account:'work'},
 {host:'vps',folder:'api-server',account:'work'}
]
export const labelOf=folder=>folder.split(/[\\/]/).filter(Boolean).at(-1)||folder
export function fullPath(host,folder){
 if(host==='pc')return (/^(?:[a-z]:[\\/]|\\\\)/i.test(folder)?folder:hosts.pc.path+folder).replaceAll('/','\\')
 return /^(?:~?\/|~$)/.test(folder)?folder:hosts.vps.path+folder
}
export function folderKey({host,folder}){
 const path=fullPath(host,folder).replace(/[\\/]+$/,'')
 return host+'|'+(host==='pc'?path.toLowerCase():path)
}
export function projectTree(pins,sessions,host){
 const groups=new Map()
 const ensure=p=>{
  const key=folderKey(p)
  if(!groups.has(key))groups.set(key,{...p,key,sessions:[]})
  return groups.get(key)
 }
 for(const p of pins)if(p.host===host)ensure({...p,pinned:true})
 for(const x of sessions)if(x.host===host)ensure({folder:x.project,host,account:x.account}).sessions.push(x)
 return [...groups.values()]
}
export function canLaunch(s,host,device){
 return !!(s.live[host]&&visible(s,device,host)&&(device!=='phone'||s.live.phone&&s.grants[host].terminal))
}
export function sessionTitle(s,host,folder){
 const base=labelOf(folder.trim())
 let title=base
 for(let i=2;s.sessions.some(x=>x.host===host&&x.title.toLowerCase()===title.toLowerCase());i++)title=base+' '+i
 return title
}
export function openProject(s,project,tool,device,id=uid()){
 const {host,folder,account}=project
 if(!canLaunch(s,host,device)||!folder.trim()||!['shell','Codex','Claude Code','Antigravity'].includes(tool))return null
 const type=tool==='shell'?hosts[host].shell:tool
 const title=sessionTitle(s,host,folder)
 const x=newSession(id,title,host,type,account,folder.trim())
 x.owner=device
 s.sessions.unshift(x)
 return x
}
// The offline design stores display choices only. Agent data and drafts remain in memory.
const prefKey='togle.astra.'
export function savePreference(key,value){
 try{localStorage.setItem(prefKey+key,JSON.stringify(value))}catch{}
}
function readPreference(key){
 try{return JSON.parse(localStorage.getItem(prefKey+key))}catch{return null}
}
export function loadPins(){
 const items=readPreference('projects')
 if(!Array.isArray(items)||!items.every(p=>p&&['pc','vps'].includes(p.host)&&typeof p.folder==='string'&&p.folder.trim()&&['work','personal'].includes(p.account)))return structuredClone(defaults)
 return items
}
export function calendarPreference(device){
 const saved=readPreference('calendar.'+device)
 return ['week','agenda'].includes(saved)?saved:device==='phone'?'agenda':'week'
}
