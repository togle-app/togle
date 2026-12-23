import {hosts,newSession,uid,canWrite,profilesFor} from './model.js'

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
export function sessionTitle(s,host,folder){
 const base=labelOf(folder.trim())
 let title=base
 for(let i=2;s.sessions.some(x=>x.host===host&&x.title.toLowerCase()===title.toLowerCase());i++)title=base+' '+i
 return title
}
export function openProject(s,project,{title,profile},device,id=uid()){
 const {host,folder,account}=project
 if(!canWrite(s,host,device)||!folder.trim()||!title.trim()||s.sessions.some(x=>x.id===id))return null
 const agent=profile&&profilesFor(host,account,s).find(p=>p.id===profile)
 if(profile&&!agent)return null
 const x=newSession(id,title.trim(),host,agent?.tool||hosts[host].shell,account,folder.trim(),undefined,agent?.id,s)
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
export const sidebar={icons:62,min:200,initial:246,max:440}
export function sidebarWidth(width,limit=sidebar.max){
 // Snap to icons instead of squeezing the tree into an unreadable column.
 if(limit<sidebar.min||width<(sidebar.icons+sidebar.min)/2)return sidebar.icons
 return Math.max(sidebar.min,Math.min(Math.round(width),limit,sidebar.max))
}
export function sidebarPreference(){
 const value=readPreference('sidebar')
 return Number.isFinite(value)&&value===sidebarWidth(value)?value:null
}
