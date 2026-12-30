import {isTimedRequest} from './time-request.js'
import {workIntent} from './automatic-tasks.js'
export const commandList=[
 ['activity','Show active work, scheduled jobs and waiting questions'],
 ['updates','Filter sessions by project, host, tool or status','Storefront'],
 ['team','Create a team','Build a checkout page with a reviewer','desktop'],
 ['suggested','Review task suggestions and their sources'],
 ['scheduled','Show schedules and their run history'],
 ['tasks','Open Tasks'],['agents','Browse terminal sessions'],['inbox','Open Inbox'],['meetings','Open Calendar'],
 ['settings','Review the Geni settings'],['models','Inspect the CLI used for normal Geni'],
 ['memory','Review remembered preferences'],['remember','Review a new preference','Show blockers first'],
 ['skills','Manage saved instructions'],['create','Create a skill with optional {input}'],
 ['connect-profile','Manage CLI profiles on this computer',null,'desktop'],
 ['setup-vps','Review server enrollment and access',null,'desktop'],
 ['email-agent','Review email checks'],['slack-agent','Review Slack checks'],['jira-agent','Review Jira checks'],
 ['github-agent','Check GitHub availability'],['calendar','Review calendar checks'],
 ['clear','Review clearing this conversation'],['help','Show commands']
]
const reserved=new Set([...commandList.map(c=>c[0]),'model','checks','schedule-agent'])
export const validSkill=(name,skills=[])=>/^[a-z0-9][a-z0-9-]{0,34}$/.test(name)&&!reserved.has(name)&&!skills.some(x=>x.name===name)
export const preferenceScopes=['Everywhere','Managing agents','Meetings']
export function preferenceIssue(agent,scope,text){
 const value=text.trim()
 if(!agent?.memory)return 'Enable Remember preferences in Geni settings first.'
 if(!preferenceScopes.includes(scope))return 'Choose where this applies.'
 if(!value||value.length>240)return 'Use 1 to 240 characters.'
 if(agent.memories.some(m=>m.toLowerCase()===value.toLowerCase()))return 'This preference is already saved.'
 if(agent.memories.length>=20)return 'Forget a preference before adding another. This computer has 20.'
 return ''
}
export function savePreferenceReview(s,device,{host,profile,scope,text}){
 const a=s.assistants[host]
 if(device!=='desk'||host!=='pc'||!a?.enabled||!s.live[host]||a.profile!==profile||
  !s.profiles.some(p=>p.id===profile&&p.host===host&&!p.hidden)||preferenceIssue(a,scope,text))return false
 const value=text.trim()
 a.memories.unshift(value)
 a.scopes={...a.scopes,[value]:scope}
 return true
}
export function expandSkill(text,skills){
 const [name,...args]=text.trim().split(/\s+/)
 const match=skills.find(x=>'/'+x.name===name.toLowerCase())
 if(!match)return null
 const input=args.join(' ')
 if(match.text.includes('{input}')&&!input)return {missing:name}
 return {text:match.text.includes('{input}')?match.text.replaceAll('{input}',()=>input):[match.text,input].filter(Boolean).join(' ')}
}
// Capture a title only after an explicit creation request. References to
// the current item belong to its conversation and keep its source link.
export function taskRequest(text){
 const match=text.trim().match(/^(?:please\s+)?(?:(?:add|create|make)\s+(?:me\s+)?(?:a\s+)?(?:new\s+)?|new\s+)(?:(work|personal)\s+)?(?:task|to-?do)\b(.*)$/i)
 if(!match||/^\s*(?:from|for|about|out of)\s+(?:this|that|the selected)\b/i.test(match[2]))return null
 const title=match[2].replace(/^\s*(?:[:–—-]\s*|(?:to|named|called)\s+)?/i,'').replace(/^["“](.+)["”]$/,'$1').trim()
 return {kind:'newTask',account:match[1]?.toLowerCase(),title}
}
export function normalCommand(text,device){
 const input=text.trim()
 const check=input.match(/^review (work|personal) (email|slack|jira|calendar) checks on (.+?)[?.]?$/i)
 if(check){
  const account=check[1].toLowerCase()
  const service={email:'mail',slack:'slack',jira:'jira',calendar:'cal'}[check[2].toLowerCase()]
  return {kind:'sourceChecks',service,account,computer:check[3].trim()}
 }
 const q=input.toLowerCase()
 const parts=input.match(/^\/([\w-]*)(?:\s+([\s\S]*))?$/)
 const open=q.match(/^(?:open|show)(?: my| the)? (tasks|agents|sessions|inbox|meetings|calendar|scheduled jobs|scheduled tasks|suggestions|suggested tasks|all tasks)[?.!]?$/)
 if(!parts&&!open){
  if(/^remember (?:that )?.+/i.test(input))return {kind:'preference',text:input.replace(/^remember (?:that )?/i,'')}
  if(/^check (?:my )?to-?dos (hourly|daily)$/i.test(input))return {kind:'checks',cadence:q.split(' ').at(-1)}
  const work=workIntent(input)
  if(work)return work
  const task=taskRequest(input)
  if(task)return task
  // Only explicit away requests open a review. Keep ordinary status questions,
  // schedules and requests about other resources in their original flow.
  const watch=q.replace(/^(?:please |(?:can|could|would) you )/,'').match(/^(?:(?:keep|continue) (?:checking|watching|monitoring)|watch|monitor|check)(?: (?:it|this|(?:this |the )?(?:friday )?(?:release|deployment|checks|fix|export)))? (?:even )?(?:while|when|after) (.+?)[?.!]?$/)
  if(device==='desk'&&watch&&/^(?:(?:my |the )?(?:laptop|computer|pc) (?:sleeps|goes offline|(?:is )?(?:closed|asleep|offline))|i close my (?:laptop|computer)|i(?: am|['’]m) away)$/.test(watch[1]))return {kind:'monitor'}
  if(isTimedRequest(input)||/^schedule (?:a |an )?(?:task|job|agent)\b/i.test(input))return {kind:'job',text:input}
  return null
 }
 const cmd=parts?parts[1].toLowerCase():({sessions:'agents',calendar:'meetings','scheduled jobs':'scheduled','scheduled tasks':'scheduled',suggestions:'suggested','suggested tasks':'suggested','all tasks':'all'}[open[1]]||open[1])
 const arg=parts?.[2]?.trim()||''
 if(['agents','inbox','meetings'].includes(cmd))return {kind:'page',page:cmd}
 if(['tasks','all','suggested','scheduled'].includes(cmd))return {kind:'page',page:'tasks',extra:{taskTab:cmd==='tasks'?'all':cmd,host:'all',taskQuery:'',detail:false}}
 if(cmd==='schedule-agent')return {kind:'job',text:arg}
 if(cmd==='goal'||cmd==='team')return arg?null:{kind:'team'}
 if(cmd==='checks'&&['','daily','hourly','off'].includes(arg.toLowerCase()))return {kind:'checks',cadence:arg.toLowerCase()||undefined}
 if(cmd==='clear')return {kind:'clear'}
 if(cmd==='activity')return {kind:'answer',intent:'work'}
 if(cmd==='updates')return {kind:'answer',intent:'updates',filter:arg}
 if(cmd==='remember')return {kind:'preference',text:arg}
 if(cmd==='create')return {kind:'skill',text:arg}
 if(['memory','skills','settings','model','models'].includes(cmd))return {kind:'settings',tab:'geni'}
 if(cmd==='connect-profile'||cmd==='setup-vps')return device==='phone'?{kind:'desktop'}:{kind:'settings',tab:cmd==='connect-profile'?'profiles':'devices',host:cmd==='setup-vps'?'vps':'pc'}
 if(['email-agent','slack-agent','jira-agent','calendar'].includes(cmd)){
  const account=arg.toLowerCase()
  if(account&&!['work','personal'].includes(account))return {kind:'guide',invalid:input}
  return {kind:'sourceChecks',account,service:{'email-agent':'mail','slack-agent':'slack','jira-agent':'jira',calendar:'cal'}[cmd]}
 }
 if(cmd==='github-agent')return {kind:'github'}
 return {kind:'guide',invalid:cmd&&cmd!=='help'?input:''}
}
