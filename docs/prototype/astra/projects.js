import {hosts,newSession,uid,canWrite,profilesFor,computers,visible} from './model.js'
import {sessionVisible} from './coordination.js'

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
// Build choices from the same visible sessions as the sidebar. A hidden
// coordinator must not reveal an unpinned folder or affect suggested titles.
export function sessionProjects(s,device,pins){
 const sessions=s.sessions.filter(x=>sessionVisible(s,device,x))
 const folders=computers(s).filter(h=>visible(s,device,h)).flatMap(h=>projectTree(pins,sessions,h))
 return {sessions,folders}
}
export function sessionTitle(s,host,folder,team=false){
 const label=labelOf(folder.trim())
 const base=team?label.slice(0,1).toUpperCase()+label.slice(1,70)+' team':label.slice(0,75)
 let title=base
 for(let i=2;s.sessions.some(x=>x.host===host&&(x.geni?.name||x.title).toLowerCase()===title.toLowerCase());i++)title=base+' '+i
 return title
}
export function openProject(s,project,{title,profile},device,id=uid()){
 const {host,folder,account}=project
 if(!canWrite(s,host,device)||!folder.trim()||!title.trim()||s.sessions.some(x=>x.id===id))return null
 const agent=profile&&profilesFor(host,account,s).find(p=>p.id===profile)
 if(profile&&!agent)return null
 const x=newSession(id,title.trim(),host,agent?.tool||s.devices[host].shell,account,folder.trim(),undefined,agent?.id,s)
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

// All three task tabs share one preference. Fit the current layout without
// overwriting the user's chosen width when a dock opens or the window shrinks.
export const taskList={min:260,max:560,detail:360}
export function taskListLayout(available,preferred){
 const {min,detail}=taskList
 const max=Math.max(min,Math.min(taskList.max,Math.floor(available)-detail))
 const initial=Math.min(368,Math.max(284,Math.round(available*.30)))
 const width=Math.min(max,Math.max(min,Number.isFinite(preferred)?Math.round(preferred):initial))
 return {min,max,width}
}
export function taskListPreference(){
 const saved=readPreference('taskList')
 return Number.isInteger(saved)&&saved>=taskList.min&&saved<=taskList.max?saved:null
}
