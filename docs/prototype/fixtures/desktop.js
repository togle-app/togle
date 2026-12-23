import install from '../../../test/ui-fixture.cjs'
import { DEFAULT_SETTINGS } from '../../../src/main/settings'
import { AI_TASKS } from '@shared/preferences'
import { replyWords } from '@shared/quote'
import { connectorSignIn, signInChoices } from '@shared/connector-signin'
import { agentOf } from '@app/AgentMark'
import { installCalls } from './meeting-call.js'
import { sessionIndex } from './meetings.mjs'
import { installCalendar } from './calendar-host.js'
import { dispatch } from './geni.js'
import { entries, profiles, profileEntries } from './work.mjs'
import { checkedWork, reviewJobs } from './reviews.mjs'
import { office, officeReport, officeUsage, usage } from './usage.mjs'

import { initialTodos, taskForSession } from './task-records.mjs'
import { installTaskExamples } from './task-examples.js'

const preview = window.parent.preview
const settings = structuredClone(DEFAULT_SETTINGS)
settings.firstMinute.done = true
settings.appearance.theme = 'system'
settings.activeAgentId = 'notes'
settings.chatgpt.planIntroSeen = true
settings.transcription.me = settings.transcription.them = 'local'
settings.transcription.language = 'en'
// The call fixture needs a notes template. Supplying an empty history prevents
// it from generating a sample call per template outside the shared agenda.
const notesTemplate = {id:'notes',name:'Meeting notes',instructions:'Summarize the call.'}
install({scenario:'tasks', todos:initialTodos, platform:'win32', settings, agents:[notesTemplate], sessions:[], readyAudio:true, names:__API_NAMES__})
const api = window.togle
const fixture = window.togleUITest
preview.sessionIndex=sessionIndex
installCalendar(preview)
installCalls(api,fixture)
try { sessionStorage.removeItem('togle.place') } catch { /* Browsers can disable storage for local files. */ }

for (const [,session] of entries('session')) {
  const {key,title,folder,line,profile}=session
  fixture.terminalTask({
    key,title,folder,line,runner:profiles[profile].runner,agent:profiles[profile].agent,
    screen:true,terminal:true,mine:true,state:session.state || 'working',
    updatedAt:Date.now()-(session.age || 0)*60000,
    log:[{id:1,at:Date.now(),kind:'you',text:'Check the changes in '+title+'.'},
      {id:2,at:Date.now(),kind:'agent',text:/[.!?]$/.test(line)?line:line+'.'}]
  },'')
}
// Inbox conversations live in shared work data, outside the runner list.
preview.loadReviews(reviewJobs(),checkedWork)

// Every sample session, including the original waiting/history fixtures and
// new tasks, has a main pane. No shell or real approval runs in this preview.
const readTasks=api.runnerTasks, readDetail=api.runnerDetail
const renamed=new Map()
function previewTask(task) {
  const profile=Object.values(profiles).find(p=>p.device==='work' && p.runner===task.runner)
  const agent=profile?profile.agent+' · '+(renamed.get(task.runner) ?? profile.name):task.agent
  return {...task,agent,screen:true,terminal:true,mine:true,pid:undefined,
    yolo:task.yolo ?? {enabled:false,version:'initial'}}
}
api.runnerTasks=async()=>(await readTasks()).map(previewTask)
api.runnerDetail=async key=>{
  const result=await readDetail(key)
  const history=await api.runnerHistory(key)
  return {...result,task:previewTask(result.task),log:[...(history?.entries || []),...result.log]}
}
preview.setYolo=async(key,enabled,version)=>{
  const {task}=await api.runnerDetail(key)
  if (task.yolo.version!==version) return
  await api.setRunnerYolo(key,enabled,version)
}

// Exercise the same waiting UI as the application with paired, in-memory data.
let promptNumber=0
preview.showWait=async(page)=>{
  const login=page==='agent-connect'
  const followup=page==='agent-question'
  const key='codex:exports'
  if (!(await api.todoList()).items.some(item=>item.task===key)) {
    const item=(await api.addTodo('Check the monthly export')).items.at(-1)
    await api.giveToRunnerTask(key,'Check the monthly export.',item)
    fixture.setTask(key,{log:[
      {id:1101,at:Date.now(),kind:'you',text:'Make sure the dates on our monthly reports match our invoices.'},
      {id:1102,at:Date.now(),kind:'agent',text:'I found two files for this month. The dates differ by one day.'},
      {id:1103,at:Date.now(),kind:'you',text:'Please check both files.'}
    ]})
    await shareTodos()
  }
  const app=connectorSignIn('https://chatgpt.com/apps/github/asdk_app_'+'0'.repeat(32))
  const id='connection-'+(++promptNumber)
  const prompt='Which export should I check first?'
  const pending=followup?[{id,kind:'question',codexInputId:id,codexFollowup:true,offersAlways:false,
    questions:[{id,text:prompt,options:['Monthly report','Invoice preview'],free:true,secret:false}]}]
    :login?[{id,kind:'question',codexInputId:id,appSignIn:app.url,offersAlways:false,
    questions:[{id,text:app.question,options:[...signInChoices],free:false,secret:false}]}]:[]
  fixture.setTask(key,{state:'waiting',line:followup?prompt:login?app.question:'Review in Terminal',pending,updatedAt:Date.now(),
    yolo:{enabled:true,version:'waiting-'+promptNumber}})
  await shareTasks()
  return key
}
preview.answerSample=async(key,id,index)=>{
  const {task}=await api.runnerDetail(key)
  const request=task.pending.find(r=>r.id===id && r.kind==='question')
  const answer=request?.questions?.[0].options[index]
  if (!answer) throw new Error('The request has changed.')
  await api.replyRunnerTask(key,id,answer)
  await shareTasks()
}

function approval(key,id) {return (key+'-'+id).replace(/[^\w-]/g,'-').padEnd(43,'0').slice(0,43)}
preview.actOnSample=async(key,action)=>{
  const {task}=await api.runnerDetail(key)
  if (action.what==='send-message') await api.sendToRunnerTask(key,replyWords(action))
  else if (['allow-once','refuse-approval'].includes(action.what) &&
    task.pending.some(item=>item.id===action.request && action.token===approval(key,item.id))) {
    await api.answerRunnerTask(key,action.request,action.what==='allow-once'?'allow-once':'refuse')
  } else throw new Error('This request is no longer available.')
  await shareTasks()
  return 'sent'
}

// Feed the paired phone from the same sample sessions as the desktop.
let revision=0
async function shareTasks() {
  const current=++revision
  const tasks=await api.runnerTasks()
  const logs = new Map(await Promise.all(tasks.map(async task=>{
    const {log,progress}=await api.runnerDetail(task.key)
    task.progress=progress
    const messages=[]
    let activity
    for (const entry of log) {
      if (entry.kind==='agent' || entry.kind==='you' || entry.kind==='note') {
        if (entry.kind==='you') activity=undefined
        messages.push(entry.kind==='you'?{...entry,delivery:'delivered'}:entry)
      } else if (activity) {
        activity.text+='\n'+entry.text
        if(entry.status==='failed') activity.status='failed'
      }
      else { activity={...entry,kind:'work'};messages.push(activity) }
    }
    return [task.key,messages]
  })))
  if (current!==revision) return
  preview.setTasks(tasks.filter(task=>task.mine).map(task=>({
    key:task.key, runner:task.runner, agent:agentOf(task), title:task.title,
    folder:task.folder, yolo:task.yolo, activity:logs.get(task.key),
    state:task.state, line:task.line, progress:task.progress, updatedAt:task.updatedAt,
    pending:task.pending.map(item=>item.kind==='question' && item.questions?.length
      ? {id:item.id,kind:'question',appSignIn:item.appSignIn,question:item.questions[0].text,choices:item.questions[0].options}
      : {...item,approval:approval(task.key,item.id)}),
    mine:true,device:task.device,read:task.read,accountChanged:task.accountChanged,
    canSend:true,commandsRunning:task.commandsRunning, remoteTerminal:true
  })))
}
// Keep the phone's paired tasks current even when the list changes via
// the desktop composer, a meeting follow-up or a new sample session.
let nextId=0
const ids=[]
const addedAt=new Map()
const links=new Map()
const assignments=new Map()
function withIds(list) {
  return {...list,items:list.items.map(item=>{
    const workId=ids[item.line] ??= 'saved-'+(++nextId)
    return {...item,workId,task:item.task ?? assignments.get(workId),createdAt:addedAt.get(workId)}
  })}
}
const readTodos=api.todoList
api.todoList=async()=>withIds(await readTodos())
async function shareTodos() {
  const {items}=await api.todoList()
  const live=new Set(items.map(item=>item.workId))
  for (const [id,key] of links) if (!live.has(key)) links.delete(id)
  for (const key of assignments.keys()) if (!live.has(key)) assignments.delete(key)
  preview.setTodos(items,[...links].map(([id,workId])=>({kind:'run',id,workId})))
}
for (const name of ['addTodo','editTodo','setTodoDone','removeTodo','clearTodos','reviewMeetingTodo']) {
  const original=api[name]
  api[name]=async(...args)=>{
    const result=await original(...args)
    if (name==='removeTodo') ids.splice(args[0].line,1)
    if (name==='clearTodos') for (const i of args[0].map(ref=>ref.line).sort((a,b)=>b-a)) ids.splice(i,1)
    if(name==='addTodo' && result?.items.length) {
      const last=withIds(result).items.at(-1)
      addedAt.set(last.workId,Date.now())
    }
    await shareTodos()
    return result?.items ? withIds(result) : result
  }
}
preview.linkReport=async({op,source,todo})=>{
  // Attaching an existing session must not send a prompt or reassign another task.
  if (op==='link-work' && source.kind==='session') {
    const list=await api.todoList()
    const item=list.items.find(t=>!t.done && t.line===todo?.line && t.text===todo?.text)
    const state=preview.get()
    if(!item || item.task || taskForSession(state,source.id) || !state.tasks?.some(t=>t.key===source.id))
      throw Error('This task or session changed. Choose it again.')
    assignments.set(item.workId,source.id)
    await shareTodos()
    fixture.emit('onTodoChanged')
    return {message:'Session linked.'}
  }
  const run=preview.get().runs?.find(row=>source.kind==='run' && row.id===source.id)
  if (!run) throw Error('This report is no longer available.')
  if (op==='unlink-work') links.delete(run.id)
  else if (!links.has(run.id)) {
    const item=todo ? (await api.todoList()).items.find(row=>row.line===todo.line && row.text===todo.text)
      : (await api.addTodo(run.title)).items.at(-1)
    if (!item) throw Error('The task changed. Choose it again.')
    links.set(run.id,ids[item.line])
  }
  await shareTodos()
  fixture.emit('onTodoChanged')
  return {message:op==='unlink-work'?'Report unlinked.':'Report linked.'}
}
preview.finishTodo=async({ref,done})=>{
  await api.setTodoDone(ref,done)
  fixture.emit('onTodoChanged')
  return {message:done?'Task resolved.':'Task reopened.'}
}
preview.addTask=async text=>{
  const added=(await api.addTodo(text)).items.at(-1)
  fixture.emit('onTodoChanged')
  return added.workId
}
preview.editTask=async(ref,text)=>{
  if (text) await api.editTodo(ref,text)
  else await api.removeTodo(ref)
  fixture.emit('onTodoChanged')
}
installTaskExamples(preview,api,fixture,shareTasks)
api.onTodoChanged(shareTodos)
void shareTodos()
api.onRunnersChanged(shareTasks)
void shareTasks()
// Reflect the profile and device fixtures in the same picker as the app.
// Labels never decide which sample launches. The runner ID does.
const runnerStatus=api.runnerStatus
const runnerLimits=api.runnerLimits
const runnerUsage=api.runnerUsage
api.runnerLimits=async runner=>usage[runner]?.limits ?? runnerLimits(runner)
api.runnerUsage=async(runner,session)=>!session && usage[runner] ? usage[runner].measured : runnerUsage(runner,session)
const signIn=api.signInAgent
const rename=api.renameAgentProfile
const startTask=api.startRunnerTask
const signedIn=new Map()
api.runnerStatus=async(...args)=>{
  const installed=await runnerStatus(...args)
  const local=profileEntries(preview.get()).filter(([,p])=>p.device==='work')
  return installed.flatMap(agent=>{
    if (!agent.installed || agent.profile || !['codex','claude'].includes(agent.runner)) return [agent]
    const matches=local.filter(([,p])=>p.runner===agent.runner || p.runner.startsWith(agent.runner+'-p-'))
    if (!matches.length) return [signedIn.get(agent.runner) ?? {...agent,login:{state:'signed-out'}}]
    return matches.map(([key,p])=>{
      const name=renamed.get(p.runner) ?? p.name
      const tag=(Object.keys(profiles).indexOf(key)+1).toString(16).padStart(32,'0')
      return {...agent,runner:p.runner,name:p.agent+' · '+name,
        profile:p.runner===agent.runner?undefined:name,login:{state:'verified',tag}}
    })
  })
}
api.signInAgent=async(runner,method)=>{
  if (method?.profile!=='default') return signIn(runner,method)
  const row=(await runnerStatus()).find(agent=>agent.runner===runner)
  if (!row) throw Error('Choose an installed agent.')
  const {accounts}=preview.get()
  signedIn.set(runner,{...row,login:{state:'verified',tag:'a'.repeat(32)}})
  if (!accounts?.Work) preview.setSampleAccounts({...accounts,Work:row.name})
  fixture.emit('onRunnersChanged')
  return runner
}
api.renameAgentProfile=async(runner,name)=>{
  if (!Object.values(profiles).some(p=>p.runner===runner)) return rename(runner,name)
  renamed.set(runner,name)
  fixture.emit('onRunnersChanged')
}
api.startRunnerTask=async request=>{
  const row=(await api.runnerStatus()).find(agent=>agent.runner===request.runner)
  const task=await startTask(request)
  if (row) fixture.setTask(task.key,{agent:row.name})
  return task
}
const laptop={device:'work',name:'Work laptop',role:'computer',me:true,online:true}
api.reachState=async()=>preview.get().twoDevices ? {
  available:true,link:'member',connection:'on',standing:'member',me:laptop,canManageDevices:false,
  devices:[laptop,{device:office.device,name:office.name,role:office.role,online:true}],acted:[],actOnThis:false
} : {available:false,devices:[],acted:[]}
api.queuedReachReplies=async()=>({queued:[],confirmations:[]})
api.reachAgentUsage=async device=>{
  if (device!==office.device || !preview.get().twoDevices) throw Error('Unknown computer.')
  return officeUsage
}
api.reachSession=async(device,key)=>{
  if (device!==office.device || !preview.get().twoDevices) throw Error('Unknown computer.')
  return {report:officeReport(key)}
}
api.reachRemoteTasks=async()=>preview.get().twoDevices ? [office] : profileEntries(preview.get()).filter(([,p])=>p.device==='mac').map(([,p])=>({
  device:p.device,name:p.host,online:true,role:'computer',canAct:true,tasks:[],
  start:{token:'p'.repeat(43),folder:'~/code/storefront',agents:[{runner:p.runner,name:p.agent+' · '+p.name}]}
}))
api.assignRemoteTask=async request=>{
  const profile=profileEntries(preview.get()).find(([,p])=>p.device===request.device && p.runner===request.runner)?.[1]
  if (!profile) throw Error('Choose a connected profile on this device.')
  const task=await startTask({runner:request.runner,prompt:request.prompt,folder:'~/code/storefront',todo:request.context?.todo})
  fixture.setTask(task.key,{agent:[profile.agent,profile.name,profile.host].join(' · ')})
  return {key:task.key}
}
api.geni = dispatch
api.listModels = async()=>[{id:'sample-model',label:'Sample model'}]
api.subscriptionAccounts = async()=>[{
  id:'chatgpt-default', provider:'chatgpt', label:'ChatGPT', shared:true,
  signedIn:preview.get().connection==='chatgpt', signingIn:preview.get().pending==='chatgpt'
}]
api.signInAccount = ()=>preview.verify('chatgpt')
api.cancelAccountSignIn = ()=>preview.cancel()
api.signOutAccount = async()=>preview.simulate('missing')
const addKey = api.addApiConnection
const save = api.updateSettings
api.addApiConnection = async input=>{
  await preview.verify('api')
  return addKey({...input,key:'sample-only'})
}
api.updateSettings = async patch=>{
  const result = await save(patch)
  document.documentElement.dataset.appearance = result.appearance.theme
  if (patch.provider==='compat' && patch.ai) preview.finishKey()
  return result
}
const listConnections = api.apiConnections
api.apiConnections = async()=>{
  if (preview.get().connection!=='api' && !preview.get().keyReady) return []
  const existing = await listConnections()
  return existing.length ? existing : [{id:'sample-api',kind:'anthropic',label:'Claude',hasKey:true,model:'sample-model',revision:1}]
}
// Keep the real Accounts UI in sync when the reviewer changes the scenario.
async function selectAccount(connection) {
  if (connection!=='api') {
    await save({ai:null,provider:'chatgpt',subscriptionAccountId:''})
    return
  }
  const [selected] = await api.apiConnections()
  if (preview.get().connection!=='api' || !selected) return
  const tasks = Object.fromEntries(AI_TASKS.map(({lane})=>[lane,{
    sourceId:selected.id, model:selected.model, effort:'low'
  }]))
  await save({ai:{tasks},provider:'compat',subscriptionAccountId:''})
}
let previous = preview.get()
preview.subscribe(()=>{
  const state = preview.get()
  if (state.twoDevices!==previous.twoDevices) fixture.emit('onReachChanged')
  if (state.accountCase!==previous.accountCase) {
    signedIn.clear()
    renamed.clear()
  }
  if (state.connection!==previous.connection && !previous.keyReady) void selectAccount(state.connection)
  if (state.connection!==previous.connection || state.pending!==previous.pending) {
    fixture.emit('onAccountsChanged')
    fixture.emit('onApiConnectionsChanged')
  }
  previous=state
  fixture.emit('onGeniChanged')
})
