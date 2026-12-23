// Exercise real local and paired hosts with a disposable CLI. The CLI refuses
// to run unless its home and working directory belong to this test.
import assert from 'node:assert/strict'
import {readFile,writeFile,unlink} from 'node:fs/promises'
import path from 'node:path'
import {seedScheduleProfile} from './schedule-chat.mjs'

export async function testPhoneServiceAgents({local,guest,root,folder,ask,until,tapLabel,tapTab,
    seeLabel,seeSummary,labels,named,capture,nativeComputer}) {
  const name='Work reports'
  const {profile}=await seedScheduleProfile({local,root,folder,name})
  const jobs=async()=> (await local.call('scheduled_jobs')).data.jobs.filter(j=>j.schedule.service && j.schedule.profile===profile.data.id)
  const grant=async(view,enabled=true)=>{
    const response=await local.call('set_device_workspace',{device:guest,view,enabled})
    assert.equal(response.result,'device_setup',JSON.stringify(response))
  }
  const check=async label=>until(()=>labels().some(a=>named(a,label)&&a.includes('enabled="true"')),label,40)
  const done=async(enabled)=>until(async()=>{
    const list=await jobs()
    return list.length===1 && list[0].schedule.service==='email' && list[0].enabled===enabled &&
      list[0].latest?.state==='finished' && !list[0].latest.session
  },'the expected background check state',30)
  await ask('/inbox')
  await check('Set up email with Geni')
  assert(!seeLabel('Check now and schedule'))
  capture('android-native-group-empty.png')
  await tapLabel('Set up email with Geni')
  await until(()=>seeSummary('Help me set up an email agent') && seeLabel('Send to Geni'),'the visible editable request',35)
  assert.equal((await jobs()).length,0)
  assert(seeSummary('Geni runs on '+nativeComputer))
  capture('android-native-service-prompt.png')
  await grant('inbox')
  await tapLabel('Send to Geni')
  await until(()=>seeSummary('Setup permission required'),'separate permission for background agents',35)
  assert(!seeLabel('Check now and schedule'))
  capture('android-native-service-permissions.png')
  await grant('inbox_agents')
  await tapLabel('Refresh hosts')
  await check('Check now and schedule')
  assert(seeSummary('Run on '+nativeComputer))
  assert(seeSummary('Geni runs on '+nativeComputer))
  assert(seeSummary(name))
  assert.equal((await jobs()).length,0)
  capture('android-native-service-review.png')
  await tapLabel('Check once')
  await done(false)
  await check('Resume checks')
  capture('android-native-service-once.png')
  await tapLabel('Resume checks')
  await done(true)
  await check('Pause checks')
  await tapLabel('Pause checks')
  await done(false)
  await check('Resume checks')
  await tapLabel('Resume checks')
  await done(true)
  await check('Pause checks')
  await grant('inbox_agents',false)
  await done(false)
  await until(()=>seeSummary('permission changed')&&!seeLabel('Pause checks'),'the revoked check controls',45)
  assert(!seeSummary('Recurring checks are on')&&!seeSummary(name))
  capture('android-native-service-revoked.png')
  await tapLabel('Back to Geni')
  await ask('Set up Inbox and Meetings')
  await until(()=>seeSummary('Review each service separately.') && seeSummary('Setup permission required'),'the two agent requests with missing access',35)
  await grant('calendar')
  await grant('calendar_agents')
  await tapLabel('Calendar')
  await check('Check now and schedule')
  assert(seeSummary('Every 30 minutes') && !seeSummary('Weekdays at 09:00'))
  capture('android-native-group-review.png')
  await tapLabel('Email')
  await until(()=>seeSummary('Setup permission required')&&!seeLabel('Check now and schedule'),'email revocation stays in effect',35)
  assert.equal((await jobs()).length,1)
  await grant('calendar_agents',false)
  await grant('calendar',false)
  await tapLabel('Back to Geni')
  await ask('/setup-vps')
  await until(()=>seeSummary('Open Togle on the managing computer and ask Geni there'),'the VPS setup guide',35)
  assert(!seeSummary('npm run') && !seeSummary('install.sh'))
  assert(!seeLabel('Check VPS sign-in'))
  capture('android-native-vps-guide.png')
  await tapLabel('Back to Geni')
  await until(()=>seeLabel('Ask Geni a question'),'return to Ask Geni')
  await ask('Check my email on Cloud every weekday')
  const hostChoice=await until(()=>{
    const rows=labels()
    return rows.some(a=>named(a,'Requested host · Cloud')) && rows.some(a=>named(a,'Show all devices')) && rows
  },'the requested missing service host is never replaced',35)
  assert(!hostChoice.some(a=>named(a,'Check now and schedule') || named(a,name)))
  capture('android-native-service-missing.png')
  await tapLabel('Back to Geni')
  const before=(await local.call('scheduled_jobs')).data.jobs
  await ask('Review builds daily at 9 on Cloud')
  const missing=await until(()=>{
    const rows=labels()
    return rows.some(a=>named(a,'Requested host · Cloud')) && rows.some(a=>a.includes('requested host isn’t available')) && rows
  },'missing named scheduler does not select the computer running Geni',45)
  assert(!missing.some(a=>named(a,'Schedule job') || named(a,'Review what the agent receives')))
  capture('android-native-schedule-missing.png')
  await tapLabel('Cancel')
  await tapTab('Ask Geni')
  await until(()=>seeLabel('Ask Geni a question'),'return after the missing device review')
  assert.deepEqual((await local.call('scheduled_jobs')).data.jobs,before)
  await grant('inbox_agents')
  await ask('/github-agent')
  await until(()=>seeSummary('Setup permission required') && seeSummary('GitHub checks'),'separate GitHub permission',40)
  assert(!seeLabel('Check now and schedule'))
  await grant('github_agents')
  await tapLabel('Refresh hosts')
  await check('Check now and schedule')
  assert(seeSummary('pull requests awaiting your review'))
  assert(seeSummary('Run on '+nativeComputer))
  capture('android-native-github-review.png')
  await tapLabel('Check once')
  await check('Resume checks')
  const reviewed=(await jobs()).filter(j=>j.schedule.service==='github')
  assert.equal(reviewed.length,1)
  assert(!reviewed[0].enabled && !reviewed[0].latest.session && reviewed[0].latest.state==='finished')
  await tapLabel('Back to Geni')
  await tapTab('Inbox')
  await until(()=>seeSummary('Tools #7 needs review') && seeSummary('Grouped service update'),'email and GitHub together in the shared Inbox',45)
  capture('android-native-github-inbox.png')
  const count=async file=>(await readFile(path.join(root,file),'utf8')).trim().split(/\r?\n/).length
  assert.equal(await count('service-checks.jsonl'),2)
  assert.equal(await count('workspace-requests.jsonl'),7)
  await grant('inbox',false)
  console.log('LDPlayer reviewed the agent on its Geni host, ran once, resumed, paused, enforced revocation and opened the VPS guide. One combined email and calendar question kept separate approvals. Unavailable named destinations stayed unassigned. GitHub needed its own permission and joined Email in one Inbox. Seven model calls and two isolated CLI checks.')
}

async function pairedSchedules({send,grant,allow,until,name,idle}) {
  const request=(action,data)=>send({operation:'schedule',data:{action,data}})
  const list=async()=>{
    const reply=await request('list')
    assert.equal(reply.result,'report')
    return reply.data
  }
  assert.equal(await list(),null)
  assert.equal((await allow('schedule_control')).result,'error')
  await grant('tasks')
  assert.equal(await list(),null)
  assert.equal((await allow('schedule_creation')).result,'error')
  assert.equal((await grant('schedule_control')).schedule_control,true)
  assert(!(await list()).schedule_setup)
  assert.equal((await grant('schedule_creation')).schedule_creation,true)
  const offer=await until(async()=>{
    const setup=(await list()).schedule_setup
    const worker=setup?.workers.find(w=>w.name.includes(name))
    return !setup?.reading && worker?.automatic && {worker:worker.key,grant:setup.grant,timezone:setup.timezone}
  },'the paired computer’s schedule offer',45)
  const title='Paired build summary'
  const draft={...offer,title,instructions:'Confidential details for the paired schedule.',
    time:'09:00',first_day:new Date(Date.now()+3*864e5).toISOString().slice(0,10),repeat:'weekdays'}
  const create=()=>request('create',draft)
  assert.deepEqual(await create(),{result:'changed',data:'saved'})
  assert.deepEqual(await create(),{result:'changed',data:'duplicate'})
  const get=async()=>{
    const report=await list()
    assert(!JSON.stringify(report).includes(draft.instructions))
    const found=report.scheduled.find(row=>row.title===title)
    assert(found)
    const target=found.details.target
    assert(report.schedule_setup.managed.some(row=>row.id===target.id && row.version===target.version))
    return {target,grant:report.schedule_setup.grant}
  }
  const change=(job,action)=>request('change',{target:job.target,action})
  const manage=(job,action)=>request('manage',{job,action})
  const job=await get()
  assert.deepEqual(await manage(job,'inspect'),{result:'managed',data:{draft}})
  assert.deepEqual(await change(job,'pause'),{result:'changed',data:'saved'})
  assert.equal((await change(job,'resume')).data,'changed')
  const paused=await get()
  assert.equal((await change(paused,'resume')).data,'saved')
  const edited={...draft,time:'10:30'}
  assert.deepEqual((await manage(await get(),{save:edited})).data,{done:'saved'})
  const updated=await get()
  assert.deepEqual((await manage(updated,'inspect')).data,{draft:edited})
  assert.deepEqual((await manage(updated,'remove')).data,{done:'saved'})
  assert(!(await list()).scheduled.some(row=>row.title===title))
  await grant('tasks',false)
  assert.equal(await list(),null)
  assert.equal((await create()).data,'denied')
  assert.equal((await change(updated,'pause')).data,'denied')
  await grant('tasks')
  assert.equal(await list(),null)
  await grant('schedule_control')
  await grant('schedule_creation')
  const next=await until(async()=>{
    const response=await list()
    return response?.schedule_setup?.can_refresh && response.schedule_setup
  },'an idle profile offered for schedule review',65)
  assert.notEqual(next.grant,offer.grant)
  assert.equal((await create()).data,'denied')
  assert.deepEqual(await idle.reads(),[],'browsing shared schedules must not start an account lookup')
  const review=async grant=>(await request('review',{grant})).data?.schedule_setup
  const stale=await review(offer.grant)
  assert.equal(stale.grant,next.grant)
  assert(stale.can_refresh && !stale.workers.find(w=>w.name.includes('Idle reports')).automatic)
  assert.deepEqual(await idle.reads(),[],'a replaced grant must not start a lookup')
  const checkedWorker=await until(async()=>{
    const fresh=await review(next.grant)
    const worker=fresh?.workers.find(w=>w.name.includes('Idle reports'))
    return !fresh?.reading && worker?.automatic && worker
  },'the schedule editor refreshed an idle profile',45)
  assert.equal(checkedWorker.remaining,53)
  assert.deepEqual(await idle.reads(),['true'])
  await grant('tasks',false)
  assert.equal(await review(next.grant),undefined)
  await idle.block()
  console.log('Paired desktop schedule creation, duplicate prevention, versioned controls, inspect, edit, removal and revocation passed.')
}

async function idleProfile(client,root) {
  assert.match(path.basename(root),/^togle-reach-fixture-[a-zA-Z0-9]{6}$/)
  const profile=await client.call('save_profile',{provider:'codex',name:'Idle reports'})
  assert.equal(profile.result,'profile')
  assert.match(profile.data.id,/^profile-\d+$/)
  const home=path.join(root,'codex',profile.data.id)
  const create=(file,value='local-only')=>writeFile(path.join(home,file),value,{flag:'wx'})
  await create('auth.json','{}')
  const owner=JSON.stringify({kind:'chatgpt',user:'fixture',workspace:'test-workspace'})
  await create('togle-account.json',owner)
  await create('allow-usage-fixture')
  const reads=async()=> {
    try { return (await readFile(path.join(home,'usage-reads.txt'),'utf8')).trim().split(/\r?\n/) }
    catch(e){ if(e.code==='ENOENT') return []; throw e }
  }
  return {
    reads,
    async block(){
      await create('usage-blocked')
      await create('config.toml','# test after schedule review\n')
    },
    async check(remote,until) {
      const candidate=async()=>{
        const report=await remote('email')
        assert.equal(report.result,'options')
        return !report.data.reading && report.data.choices.find(row=>row.name==='Idle reports · Codex')
      }
      const denied=await until(async()=>{
        const option=await candidate()
        return option && (await reads()).length>1 && option
      },'an explicit blocked included-usage response on an idle account',85)
      assert(!denied.ready)
      assert.deepEqual(await reads(),['true','false'])
      await unlink(path.join(home,'usage-blocked'))
      // A profile edit invalidates the previous cached decision.
      await writeFile(path.join(home,'config.toml'),'# test version two\n')
      const allowed=await until(async()=>{
        const option=await candidate()
        return option?.ready && option
      },'a new check for the updated profile',32)
      assert.equal(allowed.remaining,53)
      assert.deepEqual(await reads(),['true','false','true'])
      const again=await candidate()
      assert.equal(again.key,allowed.key)
      assert.equal(again.remaining,53)
      assert.deepEqual(await reads(),['true','false','true'])
      await writeFile(path.join(home,'togle-account.json'),owner.replace('test-workspace','changed'))
      const changed=await until(candidate,'the saved owner change')
      assert(!changed.ready)
      assert.deepEqual(await reads(),['true','false','true'])
      assert.equal((await client.call('scheduled_jobs')).data.jobs.some(j=>j.schedule.profile===profile.data.id),false)
      console.log('An idle Windows account needed an explicit usage decision. A configuration change refreshed both limits, a repeated review reused the reading and a changed owner invalidated it.')
    }
  }
}

async function privatePreparation({client,root,folder,profile,grant,send,until}) {
  const detail = async () => (await client.call('meeting',{id:1})).data
  const job = async () => (await client.call('scheduled_jobs')).data.jobs.find(row=>row.id===2)
  const logs = async () => (await readFile(path.join(root,'private-preparation.jsonl'),'utf8'))
    .trim().split(/\r?\n/).map(row=>JSON.parse(row))
  const initial = await detail()
  const start = await client.call('prepare_meeting',{id:1,version:initial.version,profile,folder})
  assert.equal(start.result,'job_run',JSON.stringify(start))
  const done = async (id) => until(async () => {
    const row = await job()
    if (!row?.latest || row.latest.id===id || ['starting','working'].includes(row.latest.state)) return false
    assert.equal(row.latest.state,'finished',JSON.stringify(row.latest))
    assert(!row.latest.session && !row.enabled)
    return row.latest.id
  },'a private preparation run',20)
  const first=await done()
  const local=await detail()
  assert.equal(local.preparation,'Private agenda prepared by CLI')
  assert(!local.share_preparation && !local.device_preparation)
  await grant('calendar')
  await grant('agent_setup')
  const calendar=async()=> (await send({operation:'list',data:'meetings'})).report.data.items.find(i=>i.title==='Fixture planning')
  const initialCard=await calendar()
  assert(!initialCard.prepare && !initialCard.preparation)
  const allowed=await client.call('allow_device_preparation',{id:1,version:local.version,allow:true})
  assert.equal(allowed.result,'meeting',JSON.stringify(allowed))
  const {meeting,version,grant:tag}=(await calendar()).prepare
  const req={operation:'prepare',data:{meeting,version,grant:tag}}
  assert.equal((await send(req)).result,'preparing')
  await done(first)
  const privateCard=await calendar()
  assert(!privateCard.preparation && privateCard.prepare.ready_for_review)
  assert.notEqual((await send(req)).result,'preparing')
  const shared=await client.call('share_meeting_preparation',{id:1,version:(await detail()).version,share:true})
  assert.equal(shared.result,'meeting',JSON.stringify(shared))
  const published=await calendar()
  assert.equal(published.preparation,'Private agenda prepared by CLI')
  const request=async card=>{
    const {meeting,version,grant}=card.prepare
    return send({operation:'prepare',data:{meeting,version,grant}})
  }
  const home=path.join(root,'codex',profile)
  for(const file of ['config.toml','auth.json']){
    const card=await calendar()
    assert(card.prepare)
    await writeFile(path.join(home,file),file==='config.toml'?'# changed synthetic configuration\n':'{"fixture":"changed"}')
    assert.notEqual((await request(card)).result,'preparing')
    assert(!(await detail()).device_preparation)
    assert(!(await calendar()).prepare)
    const refresh=await client.call('allow_device_preparation',{id:1,version:(await detail()).version,allow:true})
    assert.equal(refresh.result,'meeting')
    assert.notEqual((await request(card)).result,'preparing')
    assert.equal((await calendar()).preparation,published.preparation)
  }
  assert.deepEqual(await logs(),[profile,profile])
  await grant('calendar',false)
  await grant('agent_setup',false)
  console.log('A paired request ran once in the selected profile. Only the reviewed brief was shared, with no new agent or transcript.')
}

export async function serviceSetupProof({client,root,folder,other,grant,send,until,peerId}) {
  const before=(await client.call('list')).data
  const name='Work reports'
  const {profile,home}=await seedScheduleProfile({local:client,root,folder,name})
  const idle=await idleProfile(client,root)
  const jobs=async()=> (await client.call('scheduled_jobs')).data.jobs.filter(j=>j.schedule.service && j.schedule.profile===profile.data.id)
  const find=async service =>(await jobs()).find(j=>j.schedule.service===service)
  const remote=(service,confirm)=>send({operation:'agent',data:{service,confirm}})
  const local=async (service,confirm,project=folder)=>{
    const answer=await client.call('service_agent',{folder:project,request:{service,confirm}})
    assert.equal(answer.result,'service_agent')
    return answer.data
  }
  const review=async(service,use=remote,expected='available')=>until(async()=>{
    const result=await use(service)
    assert.equal(result.result,'options',JSON.stringify(result))
    const report=result.data
    assert.equal(report.service,service)
    assert(!JSON.stringify(report).includes(profile.data.id))
    assert(!JSON.stringify(report).includes(root))
    const pick=report.choices.find(c=>c.name.includes(name))
    return pick?.ready && pick.state===expected && {issued:report.issued,offer:pick.offer,change:'schedule'}
  },'the reviewed '+service+' profile in state '+expected,75)
  const allow = async(view,enabled=true)=>client.call('set_device_workspace',{device:peerId,view,enabled})
  const committed = (reply,expected)=>assert.deepEqual(reply,{result:'accepted',data:expected})
  const logs=async()=> {
    try {return (await readFile(path.join(root,'service-checks.jsonl'),'utf8')).trim().split(/\r?\n/).map(row=>JSON.parse(row).service)}
    catch(e){if(e.code==='ENOENT')return []; throw e}
  }
  const finish=async(service,expected=true)=>until(async()=>{
    const job=await find(service)
    if(!job || ['starting','working'].includes(job.latest?.state))return false
    assert.equal(job.latest.state,expected?'finished':'failed',job.latest.notice??service)
    assert.equal(job.enabled,expected)
    assert(!job.latest.session,'no CLI transcript with raw service data')
    return job
  },'the CLI service result',22)
  await pairedSchedules({send,grant,allow,until,name,idle})
  assert.equal((await allow('inbox_agents')).result,'error')
  assert.equal((await allow('github_agents')).result,'error')
  assert.equal((await allow('calendar_agents')).result,'error')
  await grant('inbox')
  await grant('calendar')
  for (const service of ['email','github','calendar']) assert.equal((await remote(service)).result,'denied')
  await grant('inbox_agents')
  assert.equal((await remote('calendar')).result,'denied')
  assert.deepEqual(await idle.reads(),['true'],'denied connections must not contact an idle account')
  await idle.check(remote,until)
  const first=await review('email')
  assert.equal((await remote('github')).result,'denied')
  assert.equal((await remote('github',first)).result,'denied')
  assert.equal((await remote('slack',first)).result,'changed')
  assert.equal((await local('email',first)).result,'changed')
  const desk=await review('email',local)
  assert.equal((await local('email',desk,other)).result,'changed')
  assert.equal((await remote('email',{...first,issued:first.issued-600})).result,'changed')
  await grant('inbox_agents',false)
  assert.equal((await remote('email',first)).result,'denied')
  await grant('inbox_agents')
  assert.equal((await remote('email',first)).result,'changed')
  const stale=await review('email')
  await writeFile(path.join(home,'config.toml'),'# synthetic setup\n',{flag:'wx'})
  assert.equal((await remote('email',stale)).result,'changed')
  assert.deepEqual(await logs(),[])
  assert.deepEqual(await jobs(),[])
  const email=await review('email')
  committed(await remote('email',email),'schedule')
  const row=await finish('email')
  assert.equal(row.schedule.repeat,'weekdays')
  assert.equal(row.schedule.time,'09:00')
  assert.equal((await remote('email',email)).result,'changed')
  assert.equal((await jobs()).length,1)
  const inbox=await send({operation:'list',data:'inbox'})
  assert(inbox.report.data.items.some(i=>i.title==='Grouped service update'))
  await grant('inbox_chat')
  const live=(await send({operation:'list',data:'inbox'})).report.data.items.find(i=>i.title==='Grouped service update')
  const chat=await send({operation:'inbox',data:{access:live.access,command:{operation:'read'}}})
  assert.equal(chat.result,'discussion')
  const pause={...await review('email',remote,'scheduled'),change:'pause'}
  committed(await remote('email',pause),'pause')
  assert(!(await find('email')).enabled)
  assert.equal((await remote('email',pause)).result,'changed')
  const resume={...await review('email',remote,'paused'),change:'resume'}
  committed(await remote('email',resume),'resume')
  assert((await find('email')).enabled)
  await grant('calendar_agents')
  const denied=path.join(root,'service-no-access')
  await writeFile(denied,'fixture',{flag:'wx'})
  committed(await remote('calendar',await review('calendar')),'schedule')
  await finish('calendar',false)
  await unlink(denied)
  committed(await remote('calendar',await review('calendar',remote,'needs_access')),'schedule')
  const appointment=await finish('calendar')
  assert.equal(appointment.schedule.repeat,'every30_minutes')
  assert.equal((await jobs()).length,2)
  await grant('inbox',false)
  assert(!(await find('email')).enabled)
  assert((await find('calendar')).enabled)
  await grant('inbox')
  assert.equal((await remote('email')).result,'denied')
  await grant('inbox_agents')
  assert.equal((await remote('email',resume)).result,'changed')
  const renewal=await review('email',remote,'reauthorize')
  assert.equal((await remote('email',{...renewal,change:'resume'})).result,'changed')
  assert(!(await find('email')).enabled)
  assert.deepEqual(await logs(),['email','calendar','calendar'])
  committed(await remote('email',renewal),'schedule')
  const renewed=await finish('email')
  assert.equal(renewed.id,row.id)
  assert.equal((await jobs()).length,2)
  assert.equal((await remote('email',renewal)).result,'changed')
  await grant('inbox_agents',false)
  assert(!(await find('email')).enabled)
  await grant('inbox_agents')
  const onceRenewal=await review('email',remote,'reauthorize')
  committed(await remote('email',{...onceRenewal,change:'check_once'}),'check_once')
  await until(async()=> (await find('email'))?.latest?.state==='finished' && (await logs()).length===5, 'a one-off verification')
  assert(!(await find('email')).enabled)
  await grant('calendar_agents',false)
  assert(!(await find('calendar')).enabled)
  assert.equal((await remote('calendar')).result,'denied')
  await grant('inbox',false)
  await grant('calendar',false)
  const once={...await review('jira',local),change:'check_once'}
  committed(await local('jira',once),'check_once')
  await until(async()=>(await find('jira'))?.latest?.state==='finished','a local once-only check')
  assert(!(await find('jira')).enabled)
  assert.deepEqual(await logs(),['email','calendar','calendar','email','email','jira'])
  await grant('inbox')
  await grant('inbox_agents')
  assert.equal((await remote('github')).result,'denied')
  await grant('github_agents')
  const code=await review('github')
  assert.equal((await remote('email',code)).result,'changed')
  assert.equal((await remote('github',first)).result,'changed')
  committed(await remote('github',code),'schedule')
  const reviewed=await finish('github')
  assert.equal(reviewed.schedule.repeat,'weekdays')
  const updates=(await send({operation:'list',data:'inbox'})).report.data
  const github=updates.items.filter(i=>i.title==='Tools #7 needs review')
  assert.equal(github.length,1)
  assert.equal(github[0].next,'Inspect the failed check')
  assert(!github[0].access)
  assert(updates.items.some(i=>i.title==='Grouped service update'))
  assert.equal(updates.checks.filter(c=>c.service==='github' && c.enabled).length,1)
  await grant('inbox_agents',false)
  assert((await find('github')).enabled)
  assert.equal((await remote('email')).result,'denied')
  const previous=await review('github',remote,'scheduled')
  await grant('github_agents',false)
  assert(!(await find('github')).enabled)
  assert.equal((await remote('github',previous)).result,'denied')
  await grant('github_agents')
  assert.equal((await remote('github',previous)).result,'changed')
  await review('github',remote,'reauthorize')
  await grant('inbox',false)
  await grant('inbox')
  assert.equal((await remote('github')).result,'denied')
  await grant('inbox',false)
  assert.deepEqual(await logs(),['email','calendar','calendar','email','email','jira','github'])
  await privatePreparation({client,root,folder,profile:profile.data.id,grant,send,until})
  assert.deepEqual((await client.call('list')).data,before)
  console.log('GitHub required separate setup, stayed in the shared Inbox and paused on withdrawal. No stale approval could restart it.')
  console.log('Service setup checked all grants, scope, quota, expiry, profile changes, initial failure, retry, pause and one-time checks. No service transcript appeared in Agents.')
}
