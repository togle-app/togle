import {rememberRules,requiresReview} from './project-rules.js'
import {hosts,newSession,uid,canWrite,profilesFor,computers,visible} from './model.js'
import {sessionVisible} from './session-state.js'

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
// A folder is a grouping of existing sessions. Never keep a second
// user-maintained inventory. Physical paths alone cannot select an account.
export const projectKey=p=>p.account+'|'+folderKey(p)
export function projectTree(sessions,host){
 const groups=new Map()
 for(const x of sessions){
  if(x.host!==host||x.archived)continue
  const p={host,account:x.account,folder:x.project}
  const key=projectKey(p)
  if(!groups.has(key))groups.set(key,{...p,key,sessions:[]})
  groups.get(key).sessions.push(x)
 }
 return [...groups.values()]
}
// Suggestions are local to the current viewer. An empty computer can start
// in its workspace or any folder the person chooses in New session.
export function sessionProjects(s,device){
 const sessions=s.sessions.filter(x=>!x.archived&&sessionVisible(s,device,x))
 const folders=computers(s).filter(h=>visible(s,device,h)).flatMap(host=>{
  const list=projectTree(sessions,host)
  function suggest(account,folder){
   const p={host,folder,account},key=projectKey(p)
   if(!list.some(f=>f.key===key))list.push({...p,key,sessions:[]})
  }
  if(device==='desk'&&host==='pc')for(const x of s.earlier||[])if(x.host===host&&x.project)suggest(x.account,x.project)
  if(!list.length)suggest('work','workspace')
  return list
 })
 return {sessions,folders}
}
export function sessionTitle(s,host,folder){
 const label=labelOf(folder.trim())
 const base=label.slice(0,75)
 let title=base
 for(let i=2;s.sessions.some(x=>x.host===host&&x.title.toLowerCase()===title.toLowerCase());i++)title=base+' '+i
 return title
}
export function openProject(s,project,{title,profile,tool},device,id=uid()){
 const {host,folder,account}=project
 if(!canWrite(s,host,device)||!folder.trim()||!title.trim()||s.sessions.some(x=>x.id===id))return null
 const offers=profile?profilesFor(host,account,s).filter(p=>p.id===profile&&(!tool||p.tool===tool)):[]
 if(profile&&(offers.length!==1||requiresReview(s,project)))return null
 const [agent]=offers
 const x=newSession(id,title.trim(),host,agent?.tool||s.devices[host].shell,account,folder.trim(),undefined,agent?.id,s)
 rememberRules(s,x)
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
