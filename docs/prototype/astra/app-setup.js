import {accounts,agentPane,canWrite,profilesFor,uid} from './model.js'
import {sessionProjects,openProject,folderKey,projectKey} from './projects.js'
import {ruleKey,requiresReview} from './project-rules.js'
import {providers,stable} from './app-contract.js'

export const providerNames={claude:'Claude Code',codex:'Codex · ChatGPT',antigravity:'Antigravity'}
const aliases={claude:/\bclaude(?: code)?\b/i,codex:/\b(?:chat\s*gpt|codex|openai)\b/i,antigravity:/\b(?:antigravity|agy)\b/i}
export const setupText='Open Claude, ChatGPT and Antigravity for Work'
export const setupMenu=()=>({input:{agents:['work','personal'].flatMap(account=>Object.keys(providers).map(provider=>({provider,account}))),open:false},context:{manual:true,choose:true}})
export const keyOf=a=>a.account+'-'+a.provider+(a.slot?'-'+a.slot:'')
const requested=text=>Object.keys(aliases).filter(k=>aliases[k].test(text))
const categories=text=>['work','personal'].filter(id=>id==='work'?/\bwork\b/i.test(text):/\b(?:personal|home)\b/i.test(text))
// The prototype recognizes example phrasings. A native model would propose
// the very same typed input. Only the host resolves identities and applies it.
export function setupIntent(text){
 const original=text?.trim()
 // Keep a follow-up in the person's draft. It isn't part of an API call.
 const task=original?.match(/(?:\s+and\s+|,\s*)(?:(?:then|please)\s+)?((?:start|work)\s+on\s+.+)$/i)
 const phrase=task?original.slice(0,task.index):original
 const localOnly=/\b(?:both|all|two)\s+(?:my\s+)?(?:computers|devices|machines)\b/i.test(phrase||'')
 const words=phrase?.replace(/\b(?:both|all|two)\s+(?:my\s+)?(?:computers|devices|machines)\b/ig,'')
 if(!words||!/\b(?:set\s*up|configure|open|launch|connect|start|add|use|organize)\b/i.test(words))return null
 const tools=requested(words)
 if(!tools.length&&!/\b(?:set\s*up|configure|connect)\b.*\bagents?\b/i.test(words))return null
 if(/\b(?:inbox|email|calendar|jira|task|reminder|vps|remote|room|team|delete|remove|send|publish|shell|instead|except|without|not|don’t|don't|never|deploy|install|uninstall|fix|build|review|prompt|terminal|implementation|schedule|every day|another computer)\b/i.test(words)||/[\\/:@]/.test(words))return null
 const scopes=categories(words),selected=tools.length?tools:Object.keys(providers)
 const segments=words.split(/\s*(?:,|;|\band\b|\bplus\b|\bthen\b)\s*/i).filter(part=>requested(part).length)
 const paired=segments.filter(part=>categories(part).length).length>1
 if(paired&&segments.some(part=>!categories(part).length&&requested(part).some(p=>p!=='antigravity')))return null
 const pairs=paired?segments.flatMap(part=>{
  const category=categories(part)
  return requested(part).flatMap(provider=>(category.length?category:provider==='antigravity'?['work']:[]).map(account=>({provider,account})))
 }):(scopes.length?scopes:['work','personal']).flatMap(account=>selected.map(provider=>({provider,account})))
 const agents=pairs.filter((a,i)=>pairs.findIndex(b=>keyOf(a)===keyOf(b))===i).flatMap(a=>{
  const many=segments.some(part=>requested(part).includes(a.provider)&&/\b(?:two|2)\s+(?:separate\s+)?(?:claude|codex|chat\s*gpt|antigravity|agy)\b/i.test(part)&&(!paired||categories(part).includes(a.account)))
  return many?[a,{...a,slot:2}]:[a]
 })
 const plural=/\b(?:all|both|every|multiple)\b/i.test(words)
 const open=/\b(?:open|start|launch|run|simultaneous(?:ly)?|at (?:the same time|once))\b/i.test(words)
 if(!agents.length||task&&(!open||agents.length!==1))return null
 return {input:{agents,open},context:{text:original,choose:!scopes.length&&!plural,localOnly,draft:task?.[1]}}
}

export function setupInput(r){
 return r.context?.manual?{...r.call.input,open:!!r.selection?.open}:r.call.input
}
export function setupReview(s,input,selection={},choose=false){
 const folders=sessionProjects(s,'desk').folders.filter(f=>f.host==='pc')
 const rows=input.agents.map(a=>{
  const key=keyOf(a),account=a.account,tool=providers[a.provider]
  const options=profilesFor('pc',account,s).filter(p=>p.tool===tool)
  const siblings=input.agents.filter(other=>other.account===account&&other.provider===a.provider)
  const rank=siblings.indexOf(a)
  const add=rank>=options.length||!!a.slot&&options.length<a.slot
  const known=options.length===1||siblings.length===options.length
  const wanted=selection.profiles?.[key]??(add?'new':known?options[rank]?.id:'')
  const profile=options.find(p=>p.id===wanted)
  const projects=folders.filter(f=>f.account===account)
  const target=selection.folders?.[account]??(projects.length===1?projects[0].key:'')
  const path=selection.paths?.[account]?.trim()
  const custom=target==='other'&&path&&/^(?:[A-Za-z]:[\\/])?[^<>:"|?*\x00-\x1f]+$/.test(path)&&!/(^|[\\/])\.\.?([\\/]|$)/.test(path)&&path.length<250&&!/^[\\/]/.test(path)
  const location=custom&&{folder:path,account,host:'pc'}
  const folder=custom?{...location,key:projectKey(location)}:projects.find(f=>f.key===target)
  const agy=a.provider==='antigravity'
  const hidden=!options.length&&s.profiles.some(p=>p.account===account&&p.host==='pc'&&p.tool===tool&&p.hidden)
  const unsupported=hidden?'Restore this profile in Settings':agy&&(!!a.slot||!profile||account!=='work'||profile.needsLogin)?'Separate agy sign-in unavailable':''
  const enabled=!unsupported&&(selection.enabled?.[key]??!choose)
  const login=!unsupported&&(wanted==='new'||!!profile?.needsLogin)
  const issue=unsupported||(!profile&&!login?'Choose a profile':!input.open?'':!folder?'Choose a folder':
   requiresReview(s,folder)?'Review project instructions':'')
  // Only reuse our own exact launch. No takeover of other windows, archived
  // sessions, task owners, or an earlier sign-in using the same label.
  const session=profile&&folder&&input.open&&s.sessions.find(x=>x.setupLaunch&&x.host==='pc'&&x.account===account&&
   x.setupLaunch===ruleKey(s,folder,profile.id)&&folderKey({host:x.host,folder:x.project})===folderKey(folder)&&
   !x.archived&&!x.frozen&&!x.taskId&&agentPane(x)?.profile===profile.id&&x.tool===profile.tool)
  return {key,account,slot:a.slot,wanted,provider:a.provider,tool,profile,options,projects,target,folder,enabled,login,issue,unsupported,agy,session}
 })
 const active=rows.filter(x=>x.enabled)
 for(const row of active){
  if(row.profile&&active.some(other=>other!==row&&other.profile?.id===row.profile.id))row.issue='Choose different accounts'
 }
 const token=stable([input.open,rows.map(r=>[r.key,r.enabled,r.issue,r.wanted,r.profile?.id,r.options.map(p=>[p.id,p.tool,p.label,p.generation,p.needsLogin]),
  input.open?[r.folder?.key,r.session?.id,r.folder&&ruleKey(s,r.folder,r.profile?.id)]:null])])
 return {rows,active,token,computer:s.devices.pc.name,open:input.open,blocked:!active.length||active.some(x=>x.issue)||!canWrite(s,'pc','desk')}
}

// Owner-only preview of a private provider return. Never accept credentials,
// email addresses or account-switch commands from an app action.
export function returnFromSignIn(s,device,request,key,previous){
 if(device!=='desk'||s.viewer==='phone'||!canWrite(s,'pc',device)||request?.status!=='waiting_for_sign_in'||request.call.action!=='agents.setup')return false
 const current=setupReview(s,setupInput(request),request.selection,request.context?.choose)
 const row=current.rows.find(r=>r.key===key)
 if(!row?.enabled||!row.login||current.token!==previous||request.approved!==previous||current.blocked)return false
 if(row.profile){
  delete row.profile.needsLogin
  row.profile.generation=(row.profile.generation||0)+1
 }else{
  const p={id:'connected-'+uid(),label:accounts[row.account].name+' '+row.tool+(row.options.length?' '+(row.options.length+1):''),tool:row.tool,account:row.account,host:'pc',generation:1}
  s.profiles.push(p)
  const selection=request.selection??={}
  ;(selection.profiles??={})[key]=p.id
 }
 return true
}

// Start each reviewed, ready row once. A provider return must not reopen a
// completed row or transfer its work to a lookalike session.
export function applySetup(s,plan,open,r){
 if(plan.blocked)return null
 const links=[]
 const selected=(r.selection??={})
 selected.profiles??={}
 for(const row of plan.active){
  selected.profiles[row.key]=row.wanted
  const prior=r.local?.links.find(p=>p.key===row.key)
  if(prior){
   if(prior.profile!==row.profile?.id||prior.generation!==(row.profile.generation||0)||
    open&&prior.session!==row.session?.id)return null
   links.push(prior)
   continue
  }
  if(row.login)continue
  let session=row.session
  if(open&&!session){
   const title=row.tool+' · '+accounts[row.account].name+(row.slot?' '+row.slot:'')
   session=openProject(s,row.folder,{title,tool:row.tool,profile:row.profile.id},'desk')
   if(!session)return null
   session.setupLaunch=ruleKey(s,row.folder,row.profile.id)
  }
  links.push({key:row.key,profile:row.profile.id,account:row.account,tool:row.tool,session:session?.id,reused:!!row.session,generation:row.profile.generation||0})
 }
 const reused=links.filter(p=>p.reused).length
 const opened=open?links.length-reused:0
 const local={links}
 if(r.context?.draft&&links.length===1&&open){
  const key='desk:'+links[0].session+':root'
  if(!s.drafts[key])s.drafts[key]=r.context.draft
  else if(s.drafts[key]!==r.context.draft)local.keepRequest=true
 }
 // Only counts leave the owner window. No profile information or draft text.
 return {result:{ready:links.length,opened,reused,skipped:plan.rows.length-plan.active.length},local}
}
