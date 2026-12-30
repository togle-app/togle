// Offline examples of the team draft that an assistant would return.
// The host resolves real session IDs and validates the draft again on save.
import {namedMembers} from './team-directory.js'
export const sampleBrief='Build Togle. Have Market & Design lead, discuss the design with Design Reviewer, and split the implementation between Togle Open and Togle Stu.'
export const readLevel=n=>/^\d+$/.test(String(n))&&Number.isSafeInteger(Number(n))?Number(n):null

const roleType=title=>/lead|coordinat|manager/i.test(title)?'lead':
 /review|quality|test/i.test(title)?'review':/design/i.test(title)?'design':
 /backend|private|service|server/i.test(title)?'backend':/engineer|implement|app|frontend|develop/i.test(title)?'app':'member'
const guidance={
 review:'Examine the proposal, challenge assumptions, check the evidence and suggest concrete improvements. Report risks and unanswered questions.',
 design:'Turn requirements into simple flows. Explain alternatives and check accessibility, error states and recovery.',
 app:'Implement the app changes you receive. Test the affected flows. Return the revision, test results and any remaining gaps.',
 backend:'Own the service changes assigned to you. Check the contract with the app developer. Verify access boundaries and report results.',
 member:'Contribute your expertise. State what you checked, what remains uncertain and who can unblock it.'
}
export function rolePrompt(team,id){
 const {members,names,roles,levels}=team
 const role=roles[id]||'Member',type=roleType(role)
 const others=members.filter(k=>k!==id)
 const namesFor=list=>list.map(k=>names[k]).join(', ')
 const peers=others.filter(k=>Number(levels[k])===Number(levels[id]))
 const reports=others.filter(k=>Number(levels[k])>Number(levels[id]))
 const lines=['You are the '+(role==='Lead'?'team lead':role.toLowerCase())+' for '+(team.name||'this team')+'.']
 if(team.topic&&!others.some(k=>team.topic.includes(names[k])))lines.push('Team goal\n'+team.topic)
 if(type==='lead'||Number(levels[id])===0&&type==='member'){
  lines.push('Own the outcome. Clarify the goal, divide the work and give the user one answer.')
  if(peers.length)lines.push('Discuss product design and unresolved decisions with '+namesFor(peers)+'.')
  if(!reports.length&&others.length)lines.push('Ask teammates for advice. There is no one at a larger level to assign work to.')
  if(reports.length)lines.push(reports.map(k=>roleType(roles[k])==='app'?'Assign app implementation and UI tests to '+names[k]+'.':roleType(roles[k])==='backend'?'Assign service work and contract tests to '+names[k]+'.':'Give '+names[k]+' the work for their role as '+roles[k].toLowerCase()+'.').join(' '))
  lines.push('Resolve blockers, compare the evidence and report what is ready, what is missing and why.')
 }else{
  lines.push(guidance[type]||guidance.member)
  if(team.reply&&id!==team.reply)lines.push('Coordinate with '+names[team.reply]+'. Return your findings to the person or agent who asked.')
  if(peers.length)lines.push('Discuss decisions with '+namesFor(peers)+'.')
 }
 return lines.join('\n\n')
}
// "Stu implements. Market & Design should lead" names its lead last.
const leads=(text,label)=>{
 const who=label.replace(/[.*+?^${}()|[\]\\]/g,'\\$&')
 return new RegExp('(?<!\\p{L})(?:led by|lead(?:er)?:|lead(?:er)? is) '+who+'(?!\\p{L})|(?<!\\p{L})'+who+
  '(?: (?:will|should|can|must|to|is|as|the|team))* (?:leads?|leader|in charge)(?!\\p{L})','u').test(text)
}
// The words next to a name suggest the role of the session chosen for it.
export function matchRole({verb='',area=''},fallback='Member'){
 return /^leads?$/.test(verb)?'Lead':/^(?:reviews?|advises)$/.test(verb)?'Reviewer':
  /^(?:backend|back-end|server|services?|apis?|database|data|infrastructure)$/.test(area)?'Backend engineer':
  /^(?:app|application|frontend|front-end|ui|website)$/.test(area)?'App engineer':
  /^(?:tests?|testing|qa)$/.test(area)?'Tester':area==='design'?'Designer':
  verb==='handles'?'Backend engineer':verb==='implements'?'App engineer':fallback
}
// A new team asks before it uses a second folder, also when its goal is sent
// later. The answer covers one session, account and lead.
export const workplace=x=>x?.folder||x?.project
export function otherFolders(people,lead){
 if(!lead)return []
 return people.filter(x=>x&&workplace(x)!==workplace(lead)).map(x=>({x,folder:workplace(x),
  key:JSON.stringify([x.id,x.host,x.account,workplace(x),lead.id,workplace(lead)])}))
}
const clean=s=>s.normalize('NFKC').toLowerCase().replace(/[#@]/g,'').replace(/\s+/g,' ').trim()
const roleOf=x=>/stu|private|backend|server|service/i.test(x.title)?'Backend engineer':
 /review|qa|test|check/i.test(x.title)?'Reviewer':/design/i.test(x.title)?'Designer':'App engineer'
export function suggestTeam(text,people,previous=null,makeAgent,leadId,directory=people,teams=[]){
 const prompt=text.trim(),lower=clean(prompt)
 if(!prompt)return {error:'Describe what the team should accomplish.'}
 const available=people.filter(x=>!previous?.members.includes(x.id))
 const words=' '+lower.replace(/[.,!?;:]/g,' ')+' '
 const anchor=available.find(x=>x.id===leadId)
 if(leadId&&!anchor)return {error:'This session is unavailable. Choose an available agent.'}
 const project=anchor?.project||available.find(x=>words.includes(' '+clean(x.project)+' '))?.project
 const fromProject=available.filter(x=>x.project===project)
 let pool=anchor?fromProject.filter(x=>x.account===anchor.account):project?fromProject:available
 const {hits,unresolved,unused,excluded}=namedMembers(prompt,directory,available,project,previous)
 const without=excluded.flatMap(x=>x.ids)
 pool=pool.filter(x=>!without.includes(x.id))
 const work=[...new Set(hits.map(h=>h.x))]
 const says=(x,phrase)=>hits.some(h=>h.x===x&&lower.includes(h.label+phrase))
 if(anchor&&!work.includes(anchor))work.unshift(anchor)
 const roles={...previous?.roles},levels={...previous?.levels},fresh=[],missing=[]
 let explicitLead=anchor||work.find(x=>hits.some(h=>h.x===x&&leads(lower,h.label)))
 // Editing a request must not silently promote the first person mentioned.
 // Reuse only a single matching team's available responder, never its roster.
 if(!explicitLead&&work.length>=2&&teams.length&&!/\b(?:only|lead|leads|leader|in charge|take over|replace)\b/i.test(prompt)){
  const match=teams.filter(t=>t.reply&&t.members.includes(t.reply)&&work.every(x=>t.members.includes(x.id)))
  if(match.length===1&&!without.includes(match[0].reply)){
   explicitLead=available.find(x=>x.id===match[0].reply)
   if(explicitLead&&!work.includes(explicitLead))work.unshift(explicitLead)
  }
 }
 const counts={one:1,two:2,three:3,four:4,five:5,six:6,seven:7}
 const requested=lower.match(/\b(one|two|three|four|five|six|seven|\d+)\s+(?:app |backend )?(?:developers?|engineers?|implementers?)\b/)
 const number=requested?counts[requested[1]]||Number(requested[1]):0
 const designer=/\bdesigners?\b/.test(lower),tester=/\btesters?\b/.test(lower)
 const wantsReview=/review|test|quality|\bqa\b/.test(lower)
 const fullProject=!previous&&project&&!anchor&&work.length===0&&!designer&&!wantsReview&&!number
 function add(role,re){
  let x=pool.find(a=>!work.includes(a)&&re.test(a.title))
  if(!x){
   x=makeAgent?.(role,pool[0],fresh)
   if(!x){missing.push(role);return}
   fresh.push(x)
  }
  if(!work.length&&!project&&pool.length)pool=pool.filter(a=>a.project===x.project&&a.account===x.account)
  work.push(x);roles[x.id]=role
 }
 if(!unresolved.length&&(!work.length||requested||anchor&&work.length===1)){
  if(!previous&&!explicitLead&&!designer&&!work.length)add('Lead',/lead|market|product|storefront/i)
  if(designer)add('Designer',/design(?! reviewer)/i)
  if((wantsReview||fullProject)&&!work.some(x=>roleOf(x)==='Reviewer'))
   add(tester?'Tester':'Reviewer',/review|test|check/i)
  if(number>6)return {error:'This preview supports six agents. Choose who to include.'}
  if(requested){
   const found=work.filter(x=>/engineer/.test(roles[x.id]||roleOf(x))&&x!==explicitLead).length
   for(let n=found;n<number;n++)add(n===1?'Backend engineer':'App engineer',n===1?/stu|private|server|backend|engineer|dev/i:/open|front|web|engineer|dev/i)
  }else{
   if(fullProject||/build|code|implement|app|frontend/.test(lower)||!previous&&work.length===1&&!wantsReview)
    add('App engineer',/open|storefront|web|front/i)
   if(fullProject||/service|private|back.?end|api|server/.test(lower))add('Backend engineer',/stu|private|server|backend/i)
  }
 }
 if(!work.length&&!unresolved.length)return {error:'Choose a matching session or add a new agent. No team changes yet.'}
 const members=[...(previous?.members||[]),...work.map(x=>x.id)]
 if(members.length+missing.length>6)return {error:'This preview supports six agents. Choose who to include.'}
 const names={...previous?.names,...Object.fromEntries(work.map(x=>[x.id,x.title]))}
 // Don't promote a worker while a named lead is still being resolved.
 const awaitingLead=unresolved.some(item=>matchRole(item)==='Lead')
 const reply=previous?.reply||explicitLead?.id||(!awaitingLead&&work[0]?.id)||''
 for(const x of work){
  const role=roles[x.id]|| (x.id===reply?'Lead':roleOf(x))
  roles[x.id]=role
  levels[x.id]=x.id===reply?0:role==='Reviewer'&&(/discuss|peer|advis/.test(lower)||says(x,' reviews'))?0:1
 }
 const title=prompt.match(/(?:called|named)\s+["“]?([\w-]+)/i)?.[1]||
  (/\btogle\b/.test(lower)?'Togle':/release|ship|launch/.test(lower)?'Release':project||'My team')
 const team={name:previous?.name||title,topic:previous?.topic||prompt,members,roles,levels,names,reply}
 return {...team,fresh,missing,unresolved,unused,...(unresolved.length?{error:unresolved[0].reason}:{}),prompts:{...previous?.prompts,...Object.fromEntries(work.map(x=>[x.id,rolePrompt(team,x.id)]))}}
}
