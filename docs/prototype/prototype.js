'use strict'

// The two device windows share only a mock workspace and review controls.
// Each renders its own app components with its own viewport and CSS.
const $ = selector=>document.querySelector(selector)
const devices = $('#devices')
const desktop = $('#desktop')
const phone = $('#phone')
const scenario = $('#scenario')
// The starting point selector belongs to the reviewer. Only the chat is shown in Togle.
const accountExamples = new Set([...document.querySelectorAll('#account-examples option')].map(option=>option.value))
const mobile = matchMedia('(max-width: 850px)')
const subscribers = new Set()
let preferred, lastOnline='missing', pending, sequence=0
let state = {connection:'missing', jobs:sampleJobs()}

function patch(change) {
  state={...state,...change}
  scenario.value=state.twoDevices?'two-devices':state.accountCase || state.connection
  for (const notify of subscribers) notify()
}
function cancel(restore=true) {
  const {guided}=state
  if (pending) {
    clearTimeout(pending.timer)
    pending.reject(new Error('Connection cancelled.'))
    pending=undefined
  }
  patch({guided:false,failed:false,pending:null,keyReady:false})
  if (restore && guided) preview.desktop.finish()
}

function simulate(connection) {
  if (state.guided || pending) cancel()
  if (connection!=='offline') lastOnline=connection
  patch({connection, failed:false, accountCase:null, accounts:null, twoDevices:false,
    sharedLimit:state.accountCase ? undefined : state.sharedLimit})
}

function showComputers() {
  if (state.guided || pending) cancel()
  lastOnline='chatgpt'
  patch({connection:lastOnline,twoDevices:true,accountCase:null,accounts:null,failed:false})
  navigate('tasks')
}

function startAccounts(example) {
  if (state.guided || pending) cancel()
  const accounts = example==='unknown-accounts' ? null : example==='no-accounts' ? {} :
    example==='one-account' ? {Work:'Codex'} : {Work:'Codex', Personal:'Codex'}
  lastOnline='chatgpt'
  patch({connection:lastOnline, twoDevices:false, accountCase:example, accounts, sharedLimit:undefined, failed:false})
  navigate('geni')
}

function complete(connection) {
  const {guided}=state
  lastOnline=connection
  patch({connection,guided:false,keyReady:false,failed:false,pending:null})
  if (guided) preview.desktop.finish()
}

function verify(provider) {
  if (pending || state.connection==='offline') return Promise.reject(new Error('Can’t connect to the desktop.'))
  patch({pending:provider,failed:false})
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{
      pending=undefined
      if (state.connection==='fail') {
        lastOnline='missing'
        patch({connection:'missing',pending:null,failed:true})
        reject(new Error('Couldn’t connect. Try again or choose another option.'))
      } else {
        if (provider==='api') patch({pending:null,keyReady:true})
        else complete('chatgpt')
        resolve()
      }
    },700)
    pending={timer,reject}
  })
}

// Local examples only. Nothing is dispatched to a worker or registered with a scheduler.
function sampleJobs() {
  const now=Date.now()
  function example(id,title,minutes) {
    const runs=[]
    let due
    for (let offset=-12;offset<=1;offset++) {
      for (const minute of minutes) {
        const date=new Date(now)
        date.setDate(date.getDate()+offset)
        date.setHours(0,minute,0,0)
        if (+date<=now) runs.unshift(+date)
        else due ??= +date
      }
    }
    return {id,version:1,paused:false,runs:runs.slice(0,12),due,minutes,
      call:{kind:'custom',instructions:title,target:'local/codex',sources:[],timing:'daily',when:due}}
  }
  return [example('check-in','Check-in',[480,660,818,990,1170]),example('brief','Morning brief',[501])]
}

function change({op,call,id,version,action}) {
  const jobs = state.jobs.slice()
  let work=state.work
  if (op==='call' && call.timing!=='now') {
    jobs.push({id:'job-'+(++sequence),version:1,call,due:call.when,paused:false,runs:[]})
  } else if (op==='reschedule' || op==='schedule') {
    const index=jobs.findIndex(job=>job.id===id && job.version===version)
    if (index<0) throw new Error('The schedule changed. Check Tasks and try again.')
    if (action==='remove') jobs.splice(index,1)
    else {
      const job=jobs[index]
      const at=Math.max(Date.now(),(job.runs[0] ?? 0)+1)
      if (action==='run') work=preview.checkedWork(job,state,at)
      const update=action==='run' ? {runs:[at,...job.runs]} :
        call ? {call,due:call.when,minutes:undefined} : {paused:action==='pause'}
      jobs[index]={...job,...update,version:version+1}
    }
  } else return {message:'Preview only. Nothing was sent.'}
  const received=work!==state.work
  patch({jobs,work})
  return {message:'Scheduled jobs updated.',received}
}
const preview = window.preview = {
  get:()=>state,
  loadReviews(jobs,checkedWork) {
    preview.checkedWork=checkedWork
    // Retain the date of every finding when its schedule is removed.
    patch({reported:Object.assign({},...jobs.map(job=>job.reports)),jobs:[...jobs,...state.jobs]})
  },
  setTerminalLayout(key,value) {
    patch({terminals:{...state.terminals,[key]:value}})
  },
  setTodos:(todos,links)=>patch({todos,links}),
  finishOfficeTask:officeDone=>patch({officeDone}),
  runSample(call,worker) {
    const id='run-'+(++sequence)
    const title=call.instructions?.trim().split('\n')[0] || (call.kind==='inbox'?'Review inbox':'Check the release')
    const run={id,title,kind:call.kind,worker:worker.id,agent:worker.name+' · '+worker.account,host:worker.host,
      at:Date.now(),status:'done',sources:call.sources || [],result:'Sample result for “'+title+'”. No command was run or sent to an agent.'}
    patch({runs:[run,...(state.runs ?? [])]})
    return {id,message:'Sample run complete.'}
  },
  readNotices:ids=>patch({readNotices:ids}),
  setTasks:tasks=>patch({tasks,work:{...state.work,sharedSessions:preview.sessionIndex(tasks)}}),
  updateWork(update) {
    const work=update(state.work)
    if (work!==state.work) patch({work})
    return work
  },
  setSampleAccounts:accounts=>patch({accounts,sharedLimit:undefined}),
  setLimit:sharedLimit=>patch({sharedLimit}),
  subscribe(listener) { subscribers.add(listener); return ()=>subscribers.delete(listener) },
  simulate, verify, cancel, change, retry:()=>simulate(lastOnline),
  setup() {
    if (state.guided) return
    patch({guided:true,failed:false})
    preview.desktop.begin()
  },
  finishKey() { if (state.keyReady) complete('api') }
}

function selectView(view) {
  preferred=view
  const visible=view==='both' && mobile.matches?'desktop':view
  devices.dataset.view=visible
  desktop.hidden=visible==='phone'
  phone.hidden=visible==='desktop'
  for (const button of document.querySelectorAll('[data-view]')) {
    button.setAttribute('aria-pressed',button.dataset.view===visible)
  }
}
function navigate(page) {
  if (state.guided) cancel(false)
  if (['agent-wait','agent-question','agent-connect'].includes(page)) {
    void preview.showWait(page).then(key=>{
      preview.desktop?.navigate('session',key)
      preview.phone?.navigate('session',key)
    })
    return
  }
  const both=page!=='geni'
  const exportReview='000000000000000000000395'
  const target=page==='email'?['inbox','mail/storefront/193']:
    page==='meeting-prep' || page==='meeting-sources'?['meetings',exportReview]:
    page==='calendar'?['meetings',{type:'calendar',mode:'agenda'}]:[page]
  // The link opens one editor. The paired frame can review the same meeting independently.
  const chooser=['meetings',{type:'calendar',mode:'sources',event:{id:exportReview}}]
  if (both || !desktop.hidden) preview.desktop?.navigate(...(page==='meeting-sources' && !desktop.hidden?chooser:target))
  if (both || !phone.hidden) preview.phone?.navigate(...(page==='meeting-sources' && desktop.hidden?chooser:target))
}
function mount(frame) {
  const name=frame.id
  frame.srcdoc=window.toglePreviewAssets?.frames[name] ?? `<!doctype html><html lang="en"><head>
    <meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
    <link rel="stylesheet" href="out/${name}.css"><script defer src="out/${name}.js"></script>
    </head><body><div id="root">Loading preview…</div></body></html>`
  frame.onload=()=>{
    const root=frame.contentDocument?.getElementById('root')
    if (root?.textContent==='Loading preview…') root.textContent='Build the local preview with npm run build --prefix docs/prototype.'
  }
}
let readyTimer
function reset() {
  clearInterval(readyTimer)
  if (pending) cancel(false)
  subscribers.clear()
  // A reset starts a new sample workspace even on a narrow screen.
  try { sessionStorage.removeItem('togle.selected') } catch { /* Local storage may be disabled. */ }
  state={connection:'missing',jobs:sampleJobs()}
  lastOnline=scenario.value='missing'
  sequence=0
  $('#terminal').disabled=true
  preview.desktop=preview.phone=preview.checkedWork=null
  mount(desktop)
  mount(phone)
  const started=Date.now()
  readyTimer=setInterval(()=>{
    if (Date.now()-started>12000) return clearInterval(readyTimer)
    if (!preview.desktop || !preview.phone) return
    clearInterval(readyTimer)
    $('#terminal').disabled=false
    openPreviewLink()
  },40)
}
$('#preview').onclick = event=>{
  const button = event.target.closest('button')
  if (!button) return
  if (button.dataset.view) selectView(button.dataset.view)
  if (button.id==='reset') {history.replaceState(null,'',location.href.split('#')[0]);reset()}
  if (button.id==='terminal') navigate('terminal')
  if (button.id==='guide') showGuide()
}
function showGuide() {
  $('#example').value = ''
  showExample()
  $('#guide-dialog').showModal()
}
function showExample() {
  const select = $('#example')
  const zoom = $('#zoom')
  zoom.setAttribute('aria-pressed','false')
  zoom.replaceChildren()
  $('#instructions').hidden = !!select.value
  $('#capture').hidden = !select.value
  if (!select.value) return
  const image = new Image()
  image.alt = select.selectedOptions[0].label
  image.src = window.toglePreviewAssets?.examples[select.value] ?? 'examples/'+select.value+'.png'
  zoom.append(image)
}
$('#example').onchange = showExample
$('#zoom').onclick = event=>{
  const zoom = event.currentTarget
  zoom.setAttribute('aria-pressed',zoom.getAttribute('aria-pressed')!=='true')
}
$('#done').onclick = ()=>$('#guide-dialog').close()
for (const link of document.querySelectorAll('#instructions a[href^="#"]')) {
  link.onclick=()=>{
    $('#guide-dialog').close()
    const page=link.hash.slice(1)
    if (location.hash===link.hash) navigate(page==='two-devices'?'tasks':accountExamples.has(page)?'geni':page)
  }
}
scenario.onchange = ()=>{
  const value=scenario.value
  if (value==='two-devices') {
    history.replaceState(null,'','#'+value)
    showComputers()
  } else if (accountExamples.has(value)) {
    history.replaceState(null,'','#'+value)
    startAccounts(value)
  } else {
    if (state.accountCase || state.twoDevices) history.replaceState(null,'',location.href.split('#')[0])
    simulate(value)
  }
}
mobile.onchange = ()=>selectView(preferred)
selectView(mobile.matches?'phone':'desktop')
reset()
function openPreviewLink() {
  if (location.hash==='#walkthrough') {
    showGuide()
    $('#example').value='team-chat'
    showExample()
  } else {
    $('#guide-dialog').close()
    const example=location.hash.slice(1)
    if (accountExamples.has(example)) return startAccounts(example)
    if (example==='two-devices') return showComputers()
    if (state.accountCase || state.twoDevices) simulate('chatgpt')
    if (['meeting-prep','meeting-sources','calendar'].includes(example)) simulate('chatgpt')
    if (['geni','tasks','agents','inbox','email','meetings','meeting-prep','meeting-sources','calendar','terminal','agent-wait','agent-question','agent-connect','scheduled'].includes(example)) navigate(example)
  }
}
window.addEventListener('hashchange',openPreviewLink)
