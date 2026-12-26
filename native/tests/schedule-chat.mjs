// Local fake profile for scheduling tests. Never touches the developer's CLI home.
import assert from 'node:assert/strict'
import { mkdir, readdir, readFile, realpath, stat, unlink, writeFile } from 'node:fs/promises'
import { randomUUID } from 'node:crypto'
import path from 'node:path'

export async function seedScheduleProfile({local,root,folder,name='Project planner'}) {
  assert.match(path.basename(root),/^togle-reach-fixture-[a-zA-Z0-9]{6}$/)
  const profile = await local.call('save_profile',{provider:'codex',name})
  assert.equal(profile.result,'profile')
  assert.match(profile.data.id,/^profile-\d+$/)
  const home = path.join(root,'codex',profile.data.id)
  assert.equal(await realpath(home),home)
  await writeFile(path.join(home,'auth.json'),'{}',{flag:'wx'})
  // The subscription record must be at least as recent as auth.json.
  // Windows can round Date.now() and the file's last write differently.
  const signIn = await stat(path.join(home,'auth.json'))
  const timestamp = new Date(Math.max(Date.now(),Math.ceil(signIn.mtimeMs))).toISOString()
  const id = randomUUID()
  const dir = path.join(home,'sessions',...timestamp.slice(0,10).split('-'))
  await mkdir(dir,{recursive:true})
  const row = (type,payload) => JSON.stringify({type,timestamp,payload})+'\n'
  await writeFile(path.join(dir,'rollout-'+timestamp.slice(0,19).replaceAll(':','-')+'-'+id+'.jsonl'),
    row('session_meta',{id,timestamp,source:'cli',cwd:folder})+
    row('event_msg',{type:'token_count',rate_limits:{limit_id:'codex',plan_type:'plus',
      primary:{used_percent:44,window_minutes:300,resets_at:Math.floor(Date.now()/1000)+3600}}}),{flag:'wx'})
  return {profile,home}
}
const title = 'Review storefront changes'
const create = title + ' every weekday at 9 AM'
const move = 'Move ' + title + ' to 10:30 AM'
const remove = 'Remove ' + title

async function ready(local,until,names) {
  await until(async () => {
    const reply = await local.call('agent_usage')
    assert.equal(reply.result,'agent_usage')
    return !reply.data.pending && names.every(name => reply.data.profiles.some(p => p.name === name && p.limits.length))
  },'the local usage snapshot for the test profile',90)
}

async function workspaceLogs(root) {
  const read=async name=>{
    try{
      return (await readFile(path.join(root,name),'utf8')).trim().split(/\r?\n/).filter(Boolean).map(JSON.parse)
    }catch (e) {
      if(e.code==='ENOENT')return []
      throw e
    }
  }
  const models=await read('workspace-models.jsonl')
  const requests=await read('workspace-requests.jsonl')
  assert.equal(models.length,requests.length,'every selected model received the question')
  return requests
}

async function workspaceAnswer({client,context,folder,until,text,review}) {
  const started=await client.call('ask_geni_workspace',{context,folder,prompt:{text,review}})
  if(started.result==='error')return started
  assert.equal(started.result,'geni_ticket',JSON.stringify(started))
  return until(async()=>{
    const answer=await client.call('geni_answer',{ticket:started.data})
    return answer.result!=='geni_pending' && answer
  },'the selected desktop model to answer '+text,30)
}

export async function testDesktopScheduleChat({local,ipc,root,folder,other,until}) {
  const jobs = async () => (await local.call('scheduled_jobs')).data.jobs
  assert.deepEqual(await jobs(),[])
  const unavailable=await workspaceAnswer({client:local,context:'missing',folder,until,text:'/activity'})
  assert.equal(unavailable.result,'error','no generated answer without a model')
  assert.deepEqual(await workspaceLogs(root),[])
  const {profile} = await seedScheduleProfile({local,root,folder})
  await seedScheduleProfile({local,root,folder,name:'UX planner'})
  const account = await local.call('use_geni_profile',{profile:profile.data.id})
  assert.equal(account.result,'geni_connection',JSON.stringify(account))
  const context = account.data.context
  assert(context)
  await ready(local,until,['Project planner','UX planner'])
  for(const text of ['togle-pair:v2:FAKE.room:AA1234','togle-recovery:v1:fake:sample','My sign-in code is 123456']) {
    const rejected=await workspaceAnswer({client:local,context,folder,until,text})
    assert.equal(rejected.result,'error')
    assert.match(rejected.data,/Keep sign-in codes/)
    assert(!rejected.data.includes(text))
  }
  assert.deepEqual(await workspaceLogs(root),[])
  let count=0
  const send=async (text,review,client=local,project=folder)=>{
    const reply=await workspaceAnswer({client,context,folder:project,until,text,review:review?.ticket})
    const requests=await workspaceLogs(root)
    assert.equal(requests.length,++count,'each request must reach the selected model once including '+text)
    assert.equal(requests.at(-1).view,'desktop')
    return reply
  }
  const answer=async (control,...args)=>{
    const reply=await send(...args)
    assert.equal(reply.result,'geni_workspace',JSON.stringify(reply))
    if(control==='open') assert(Object.hasOwn(reply.data.control,'open'),JSON.stringify(reply.data))
    else assert.equal(reply.data.control,control,JSON.stringify(reply.data))
    assert.match(reply.data.text,/^AI (report|checked)/)
    return reply.data
  }
  for(const text of ['/activity','Who are you?','Which model are you using?','/help']) {
    const data=await answer('answer',text)
    assert(!data.schedule)
  }
  for(const text of ['Show Inbox','/updates','/goal Review home','/checks','/memory',
    '/remember fixture-private-teaching','/models','/skills','/schedule-agent Sample']) {
    const data=await answer('open',text)
    assert(!data.schedule)
  }
  const failOnce=async (...args)=>{
    const flag=path.join(root,'workspace-fail')
    await writeFile(flag,'once',{flag:'wx'})
    try{
      const result=await send(...args)
      assert.equal(result.result,'error',JSON.stringify(result))
    }finally{
      await unlink(flag)
    }
  }
  await failOnce('Show Inbox')
  const ok=async (...args)=>(await answer('schedule',...args)).schedule
  const review=async (text,action)=>{
    const data=await ok(text)
    assert.equal(data.review?.confirm,action,JSON.stringify(data))
    assert.match(data.review.ticket,/^[a-f0-9]{32}$/)
    return data.review
  }
  const pick=async ()=>{
    const data=await ok(create)
    assert.deepEqual(data.choose?.workers.map(w=>w.split(' · ')[0]),['Project planner','UX planner'],JSON.stringify(data))
    return data.choose
  }
  const chosen=await pick()
  await answer('choose_again','5',chosen)
  const first=(await ok('1',chosen)).review
  await answer('review_expired','1',chosen)
  assert.match(first.description,/09:00/)
  assert.match(first.description,/Project planner/)
  assert.deepEqual(await jobs(),[])
  const second=await ipc()
  try{
    await answer('review_expired','yes',first,second)
  }finally{second.close()}
  assert.match((await ok('Schedule',first,local,other)).note,/expired or changed/)
  await answer('review_expired','yes',first)
  const cancelled=(await ok('1',await pick())).review
  assert.match((await ok('Cancel',cancelled)).note,/unchanged/)
  await answer('review_expired','yes',cancelled)
  assert.deepEqual(await jobs(),[])
  const item=(await ok('1',await pick())).review
  await failOnce('Schedule',item)
  assert.deepEqual(await jobs(),[],'a failed model call cannot approve a job')
  assert.match((await ok('Schedule',item)).note,/Scheduled the task/)
  await answer('review_expired','yes',item)
  const [job]=await jobs()
  assert.equal((await jobs()).length,1)
  assert.equal(job.schedule.profile,profile.data.id)
  assert.equal(job.schedule.title,title)
  assert.equal(job.schedule.instructions,title)
  assert.equal(job.schedule.repeat,'weekdays')
  assert.equal(job.schedule.time,'09:00')
  assert.match((await ok('Have Project planner '+create)).note,/already scheduled/)
  const change=await review(move,'change')
  assert.match(change.description,/10:30/)
  const paused=await local.call('set_schedule_enabled',{id:job.id,version:job.version,enabled:false})
  assert.equal(paused.result,'scheduled_job')
  assert.match((await ok('Save changes',change)).note,/expired or changed/)
  assert.deepEqual(await jobs(),[paused.data])
  const newer=await review(move,'change')
  assert.match(newer.description,/stay paused/)
  assert.match((await ok('Save changes',newer)).note,/Saved/)
  const [moved]=await jobs()
  assert.equal(moved.id,job.id)
  assert.equal(moved.enabled,false)
  assert.equal(moved.version,job.version+2)
  assert.equal(moved.schedule.time,'10:30')
  const old=await review(remove,'remove')
  const last=await review(remove,'remove')
  await answer('review_expired','Remove',old)
  assert.deepEqual(await jobs(),[moved])
  assert.match((await ok('Remove',last)).note,/Removed/)
  assert.deepEqual(await jobs(),[])
  const history=await local.call('geni_history',{context,command:{action:'open'}})
  assert.deepEqual(history.data.turns,[],'no control exchange was added to the private transcript')
  console.log('Desktop Geni made '+count+' verified model calls. Disconnected and failed turns made no changes. Reviews required the same window, folder, account and current version, with one use only.')
}

export async function testPhoneScheduleChat({local,guest,folder,root,context,nativeComputer,until,ask,openGeni,composer,seeComposer,tapLabel,labels,named,capture}) {
  // A submitted button label can also be visible in the transcript.
  const button = (label,nodes=labels()) => nodes.some(row=>named(row,label)&&row.includes('class="android.widget.Button"')&&row.includes('clickable="true"'))
  // Use one accessibility snapshot per assertion. A transient empty dump
  // cannot prove that a button disappeared or that a review was revoked.
  const screen = (exact,parts=[],check=()=>true) => {
    const nodes=labels()
    return nodes.length>0 && exact.every(label=>nodes.some(a=>named(a,label))) &&
      parts.every(text=>nodes.some(a=>a.includes(text))) && check(nodes)
  }
  const received = async message => until(()=>screen([composer],[message]),'reply from desktop Geni with '+message,35)
  const report = async () => (await local.call('scheduled_jobs')).data
  const job = async () => (await report()).jobs.find(row=>row.schedule.title===title)
  const work = async () => (await local.call('list')).data.map(row=>[row.id,row.pid])
  const prior = await work()
  const before = (await report()).jobs
  const grant = async (view,enabled) => {
    const reply = await local.call('set_device_workspace',{device:guest,view,enabled})
    assert.equal(reply.result,'device_setup')
    assert.equal(reply.data.phones.find(p=>p.device===guest)[view],enabled)
  }
  const {profile,home} = await seedScheduleProfile({local,root,folder})
  await grant('schedule_control',true)
  await grant('schedule_creation',true)
  await openGeni()
  await until(seeComposer,'phone assistant',35)
  await ready(local,until,['Project planner'])
  // Work with a time is one step. No model reads it.
  await ask(create)
  const first = await until(job,'one job from the sentence',45)
  await until(()=>screen([title],[' at 09:00 ',nativeComputer],nodes=>button('View schedule',nodes)),
    'when and where the new schedule runs',35)
  capture('android-native-schedule-ask.png')
  assert.equal(first.schedule.profile,profile.data.id)
  assert.equal(first.schedule.instructions,title)
  assert.equal(first.schedule.repeat,'weekdays')
  assert.equal(first.schedule.time,'09:00')
  assert.deepEqual((await report()).phone_jobs,[first.id])
  assert.deepEqual(await workspaceLogs(root),[])
  const differentOwner=await workspaceAnswer({client:local,context,folder,until,text:remove})
  assert.equal(differentOwner.result,'geni_workspace',JSON.stringify(differentOwner))
  assert.match(differentOwner.data.schedule.note,/phone schedule|one matching schedule/,'The desktop chat cannot claim a phone job')
  await ask(move)
  await until(()=>screen(['Schedule on '+nativeComputer],['10:30'],nodes=>button('Save changes',nodes)),'Move review from desktop Geni',35)
  const pause = await local.call('set_schedule_enabled',{id:first.id,version:first.version,enabled:false})
  assert.equal(pause.result,'scheduled_job')
  await tapLabel('Save changes')
  await received('That review expired or changed.')
  assert.equal((await job()).version,first.version+1)
  assert.equal((await job()).schedule.time,'09:00')
  await ask(move)
  await until(()=>screen([],['stay paused'],nodes=>button('Save changes',nodes)),'second review on the paused version',35)
  capture('android-native-schedule-change.png')
  await tapLabel('Save changes')
  const moved = await until(async()=> {
    const row=await job()
    return row?.version===first.version+2 && row
  },'one change in the shared project')
  assert.equal(moved.id,first.id)
  assert.equal(moved.enabled,false)
  assert.equal(moved.schedule.time,'10:30')
  await received('Saved the schedule changes on')
  await ask(remove)
  await until(()=>button('Remove'),'removal review from desktop Geni',35)
  await tapLabel('Cancel')
  await received('Your schedules are unchanged.')
  assert.deepEqual(await job(),moved)
  await ask(remove)
  await until(()=>button('Remove'),'explicit removal review',35)
  capture('android-native-schedule-confirm.png')
  await tapLabel('Remove')
  await until(async()=>!(await job()),'the reviewed schedule removed')
  await received('Removed')
  assert.deepEqual((await report()).jobs,before)
  await ask(create)
  const second = await until(job,'the same schedule once more',45)
  await ask(remove)
  await until(()=>screen([],['AI checked your request.'],nodes=>button('Remove',nodes)),'a pending approval',35)
  const calls=await workspaceLogs(root)
  assert.equal(calls.filter(row=>row.view==='paired project').length,9)
  assert.equal(calls.filter(row=>row.view==='desktop').length,1)
  assert(calls.every(row=>row.model===calls[0].model))
  await grant('schedule_creation',false)
  await until(()=>screen([composer],[],nodes=>!button('Remove',nodes)),'revocation invalidated the open proposal',42)
  await grant('schedule_control',false)
  const kept=await job()
  assert.equal(kept.id,second.id)
  assert.equal(kept.enabled,false,'a schedule of the phone pauses with its permission')
  const removed=await local.call('remove_scheduled_job',{id:kept.id,version:kept.version})
  assert.notEqual(removed.result,'error',JSON.stringify(removed))
  assert.deepEqual((await report()).jobs,before)
  assert.deepEqual(await work(),prior)
  assert(!(await readdir(home)).some(name=>/^fixture-\d+\.txt$/.test(name)))
  console.log('LDPlayer Ask Geni scheduled a sentence in one step, then moved, kept and removed that schedule after a review. Revocation closed a fresh proposal, leaving every other job and terminal intact.')
}
