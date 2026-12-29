// A fixture for checkout-local file inspection. No file or CLI is accessed.
import {canWrite,agentPane,profilesFor} from './model.js'
import {folderKey} from './projects.js'

const template='# Project instructions\n\n- Keep changes within the request.\n- Run the relevant tests and report missing checks.'
const standard='# Storefront\n\n- Keep dates in the report time zone.\n- Run pnpm test export before reporting success.\n- Report the branch and revision. Never publish.'
export function checkout(x){
 return {host:x.host,account:x.account,folder:x.folder||x.project}
}
const key=x=>JSON.stringify([x.account,folderKey(checkout(x))])
export function rulesAt(s,x){
 const sample=x.account==='work'&&checkout(x).folder==='storefront'
 return s.ruleFiles?.[key(x)]||{rev:0,body:sample?standard:'',claude:sample?'# Claude notes\nKeep the final review short.':'',base:sample?'3bf18a2':'build'}
}
export function seedRules(s,change,x={host:'pc',account:'work',folder:'storefront'}){
 const now=rulesAt(s,x)
 ;(s.ruleFiles??={})[key(x)]={...now,...change,rev:now.rev+1}
}
export const starterRules=template
export const importsRules=file=>/^@(?:\.\/)?AGENTS\.md\s*$/m.test(file.claude)
export function ruleRoute(file,tool,capable=true){
 if(file.blocked)return 'Could not verify this path'
 if(!file.body)return 'No shared file'
 if(!capable)return 'Check installed version'
 if(tool==='Claude Code'){
  if(importsRules(file))return 'CLAUDE.md → AGENTS.md'
  if(file.claude)return 'CLAUDE.md takes priority'
  return 'AGENTS.md · supported versions'
 }
 if(tool==='Codex'&&file.override)return 'AGENTS.override.md takes priority'
 return ['Codex','Antigravity','Grok','Grok Build'].includes(tool)?'AGENTS.md':'Support unknown'
}
export function expectedRoute(file,p){
 if(p.instructions===false)return 'Project instructions disabled'
 if(file.blocked)return ruleRoute(file,p.tool)
 if(p.tool==='Claude Code'&&file.ancestor&&!importsRules(file))return 'Parent Claude notes take priority'
 if(p.tool==='Codex'){
  const length=new TextEncoder().encode(file.override||file.body).length+(p.earlierBytes||0)
  const max=p.maxBytes??32768
  if(length>max)return 'May be incomplete · '+Math.floor(max/1024)+' KiB limit'
 }
 return ruleRoute(file,p.tool,p.supported!==false)
}
export function requiresReview(s,target){
 const f=rulesAt(s,target)
 return !!(f.blocked||f.previous!==undefined)
}
export function reviewFile(s,device,x,token){
 const id=x&&agentPane(x)?.profile
 if(!id||x.archived||x.frozen||device!=='desk'||!canWrite(s,x.host,device)||ruleKey(s,x,id)!==token)return false
 const f=rulesAt(s,x)
 if(f.blocked||f.previous===undefined)return false
 delete f.previous
 return true
}
export function ruleKey(s,x,profile){
 const p=profilesFor(x.host,x.account,s).find(p=>p.id===profile)
 const f=rulesAt(s,x)
 return JSON.stringify([key(x),s.devices[x.host]?.pairedRevision,p?.id,p?.tool,p?.generation,f.rev,f.base,p?.instructions,p?.supported,p?.earlierBytes,p?.maxBytes])
}
export function rememberRules(s,x){
 const pane=agentPane(x)
 if(!pane)return
 const f=rulesAt(s,x)
 x.ruleStart={rev:f.rev,base:f.base,route:expectedRoute(f,profilesFor(x.host,x.account,s).find(p=>p.id===pane.profile)||{tool:pane.type})}
}
export function editRules(s,device,id,expected,action,body){
 const x=s.sessions.find(t=>t.id===id),profile=x&&agentPane(x)?.profile
 if(device!=='desk'||!x||x.frozen||x.archived||!profile||!canWrite(s,x.host,device)||
    !profilesFor(x.host,x.account,s).some(p=>p.id===profile&&p.tool===x.tool)||
    expected!==ruleKey(s,x,profile))return false
 const f=rulesAt(s,x)
 if(requiresReview(s,x))return false
 if(action==='import'&&f.body&&f.claude&&!importsRules(f)){
  seedRules(s,{claude:'@AGENTS.md\n\n'+f.claude},x)
 }else if(action==='save'&&!f.body&&body===starterRules){
  seedRules(s,{body},x)
 }else return false
 return true
}
