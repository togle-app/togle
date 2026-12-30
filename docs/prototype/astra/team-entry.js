import {agentPane,canWrite,profilesFor,uid,visible} from './model.js'
import {agentReady} from './session-state.js'
import {sessionProjects} from './projects.js'
import {mailProblem} from './terminal-talk.js'
import {suggestTeam} from './team-policy.js'
import {namedMembers} from './team-directory.js'
import {uniqueTeamName} from './team-models.js'
import {roomAsk,roomById,roomChoices,saveRoom} from './team-chat.js'

// Geni, Today and the command palette use the same intent. A bare command
// opens the editor. Creating a roster and giving it work are distinct.
const creation=/^(?:(?:(?:can you|could you)\s+)?(?:please\s+)?(?:create|start|form|make|assemble|set up|build|new)|i (?:want|need))\s+(?:(?:me|a|my|new|an|agent|project|the|another)\s+)*team\b(?!\s+(?:meeting|stand[ -]?up|calendar|dinner|event|page|lunch|call|update|sync|chat|status|name)\b)/i
export function cleanGoal(text){
 const t=text.trim()
 const goal=t.replace(creation,'').trim()
 const verb=goal.match(/^(?:to|that will|that can)\s+([\s\S]+)/i)
 return creation.test(t)&&verb?verb[1][0].toUpperCase()+verb[1].slice(1):t
}
export function teamRequest(text){
 const t=text.trim()
 const slash=t.match(/^\/team(?:\s+([\s\S]+))?$/i)
 if(slash)return {brief:slash[1]||'',run:false}
 if(creation.test(t))return {brief:t,run:false}
 const ask=t.match(/^(?:please\s+)?(?:ask|tell|have|send to|give)\s+(?:team\s+)?#([\w-]+)(?:\s+to\s+|[:,-]\s*|\s+)([\s\S]+)$/i)
 if(ask)return {target:ask[1],brief:ask[2],run:true}
 return null
}
export function teamWork(text,release=false){
 const brief=text.replace(/^\/goal\s*/i,'').trim()
 const verified=release||(!creation.test(brief)&&/\b(?:implement|fix|build|improve|refactor)\b/i.test(brief)&&/\b(?:review|verify)\b/i.test(brief)&&!/\b(?:designer|developers?|implementers?|lead)\b/i.test(brief))
 return verified?{verified:true,release,text:cleanGoal(brief)}:{brief,run:!!brief}
}
const changeRoster=/\b(?:except|without|excluding|instead|only|not|leave out|exclude|in charge|take over|replace|omit|don’t|don't)\b/i
export function existingTeam(s,brief,target){
 if(!target&&changeRoster.test(brief))return null
 const text=brief.toLowerCase().replace(/[^\p{L}\p{N}-]+/gu,' ').trim()
 const hits=s.rooms.filter(t=>target?t.name.toLowerCase()===target.toLowerCase():
  t.name.length>2&&(' '+text+' ').includes(' '+t.name.toLowerCase()+' '))
 if(hits.length!==1)return null
 if(s.sessions?.length){
  const people=s.sessions.filter(x=>agentPane(x)&&visible(s,'desk',x.host))
  const mentioned=namedMembers(brief,people,people)
  if(mentioned.excluded.some(row=>row.ids.some(k=>hits[0].members.includes(k))))return null
  if(target)return hits[0]
  if(mentioned.unresolved.some(h=>h.name.toLowerCase()!==hits[0].name.toLowerCase())||
     mentioned.hits.some(h=>!hits[0].members.includes(h.x.id)))return null
 }
 return hits[0]
}
// A request such as "discuss with A, implement with B and C" omits
// the agent the user is already addressing. Keep the saved responder.
// This produces a preview only. No new member can be invited here.
export function teamDestination(s,device,text,account){
 const explicit=teamRequest(text)
 if(explicit||device!=='desk')return explicit
 const brief=text.trim()
 const request=brief.replace(/^(?:(?:can|could) you |please )+/i,'')
 const addressed=request.match(/^ask (.+?) to (.+)$/i)
 const action=addressed?.[2]||request
 if(!/^(?:fix|build|improve|implement|refactor|debug|optimi[sz]e|make|delegate)\b/i.test(action)||
    !/\b(?:with|delegate)\b/i.test(action))return null
 const directory=s.sessions.filter(x=>agentPane(x)&&visible(s,device,x.host))
 const {hits,unresolved,excluded}=namedMembers(action,directory,directory)
 const named=new Set(hits.map(h=>h.x.id))
 const review={brief,plain:true,run:false}
 if(named.size<2)return null
 if(changeRoster.test(action)||/\bleads?\b/i.test(action)||unresolved.length||excluded.length)return review
 const match=(s.rooms||[]).filter(t=>t.reply&&t.members.includes(t.reply)&&
  (!addressed||t.names[t.reply]?.toLowerCase()===addressed[1].toLowerCase())&&
  [...named].every(k=>t.members.includes(k))&&t.members.every(k=>{
   const x=directory.find(a=>a.id===k)
   return x&&!x.archived&&(named.has(k)||k===t.reply)&&(!account||account==='all'||x.account===account)
  }))
 if(match.length===1)return {brief:action,target:match[0].name,run:true}
 return account&&account!=='all'||!s.rooms?.length?null:review
}
export function proposeRoster(s,device,text,{lead,previous,account,extra=[]}={}){
 const within=x=>!account||account==='all'||x.account===account
 const directory=s.sessions.filter(x=>within(x)&&agentPane(x)&&visible(s,device,x.host))
 const reason=x=>x.archived?'Archived':x.frozen||x.closed?'Stopped':!s.live[x.host]?s.devices[x.host].name+' is offline':
  !canWrite(s,x.host,device)?'Read only':!agentReady(s,x)?'Check the agent profile':mailProblem(s,x)
 const choices=roomChoices(s,device).filter(x=>within(x)&&!reason(x))
 const projects=sessionProjects(s,device).folders.filter(p=>canWrite(s,p.host,device)&&(!account||account==='all'||p.account===account))
 function makeAgent(role,x,fresh){
  const p=x?projects.find(a=>a.host===x.host&&a.account===x.account&&a.folder===x.project):projects[0]
  if(!p)return null
  const options=profilesFor(p.host,p.account,s).filter(p=>!p.needsLogin&&p.mail==='connected')
  const profile=options.find(a=>a.id!==agentPane(x)?.profile&&!fresh.some(f=>f.profile===a.id))||options[0]
  if(!profile)return null
  const used=[...choices,...extra,...fresh]
  let title=role,i=2
  while(used.some(a=>a.title===title))title=role+' '+i++
  return {id:uid(),title,profile:profile.id,tool:profile.tool,host:p.host,account:p.account,project:p.key,folder:p.folder}
 }
 const review=!lead&&!previous&&teamDestination(s,device,text,account)?.plain
 const p=suggestTeam(text,choices,previous,makeAgent,lead,directory,review?s.rooms:[])
 if(p.error&&!p.unresolved?.length)return p
 for(const item of p.unresolved||[]){
  const named=directory.filter(x=>item.ids.includes(x.id))
  const live=named.filter(x=>!x.archived)
  if(live.length===1){
   const x=live[0]
   item.reason=reason(x)
   if(x.closed&&!x.frozen)item.stopped=x.id
  }
  item.candidates=choices.filter(x=>!p.members.includes(x.id)&&!extra.some(a=>a.id===x.id))
    .map(x=>x.id).sort((a,b)=>Number(item.ids.includes(b))-Number(item.ids.includes(a)))
 }
 if(!previous)p.name=uniqueTeamName(s,p.name)
 return p
}
// Do not leave a partial team, new agents or a cleared draft when a send
// fails, e.g. if the selected agent went offline during the review.
export function createTeam(s,device,form,id,request,now=Date.now()){
 if(roomById(s,id)||form.unresolved?.length||form.error)return false
 const scratch=structuredClone(s)
 if(!saveRoom(scratch,device,{...form,topic:cleanGoal(form.topic||'')},id))return false
 const r=roomById(scratch,id)
 if(request&&(!r.reply||!roomAsk(scratch,device,id,r.version,r.reply,cleanGoal(request),now,id+'-start')))return false
 if(request)r.highlights=true
 if(!request&&r.topic&&r.reply)scratch.drafts[device+':room:'+r.id+':'+r.version+':message']=r.topic
 Object.assign(s,scratch)
 return r.id
}
