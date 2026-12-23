const assert = require('node:assert/strict')

module.exports = async function checkTaskReview({open,T,agent,openDeviceTasks,openTaskList}) {
  const savedTasks = [
    {text:'Review the onboarding copy',done:false},
    {text:'Send the price comparison',done:false,task:'claude:s2'},
    {text:'Write the release notes',done:false,task:'claude:s3'},
    {text:'Check the new column',done:false,task:'codex:t1'},
    {text:'Read the nightly report',done:false,task:'remote:srv:hermes:report'},
    {text:'Send the invoice to Marta',done:true},
  ]
  const ui = await open(T,agent,1280,undefined,{reach:true,savedTasks,remoteUsage:true})
  try {
    const row = name => ui.evaluate("Array.from(document.querySelectorAll('.tw-row')).find(b=>b.title==="+JSON.stringify(name)+").click()")
    const current = "document.querySelector('.tw-intro h2')?.textContent"
    const first = "document.querySelector('[data-group=Important] .tw-row')"
    const update = (key,change) => ui.evaluate('window.togleUITest.setTask('+JSON.stringify(key)+','+JSON.stringify(change)+')')
    await ui.wait("document.querySelectorAll('.tw-row').length===6 && document.querySelector('.tw-row[data-kind=working]')")
    assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.workspace-nav button .nav-count')].map(b=>[b.parentElement.ariaLabel,b.textContent]).filter(([tab])=>['Tasks','Agents'].includes(tab))"),[['Tasks','1'],['Agents','3']])
    assert.doesNotMatch(await ui.evaluate("document.querySelector('.tw-list').innerText"),/Clean the build folder|Rebuild the pricing page|Port the settings screen|Add the status column/)
    await row('Send the price comparison')
    await ui.wait(current+"==='Send the price comparison' && document.querySelector('.task-reply textarea')")
    const entries = [
      {id:51,at:Date.now()-9e4,kind:'you',text:'Find a plan for our team that includes guest access.'},
      {id:52,at:Date.now()-8e4,kind:'step',step:'read',text:'Read the plan descriptions'},
      {id:53,at:Date.now()-7e4,kind:'agent',text:'Both plans cover everyone on the team.'},
      {id:54,at:Date.now()-6e4,kind:'you',text:'Which one has the lower monthly price?'},
      {id:55,at:Date.now()-5e4,kind:'agent',text:'The **Starter plan** is €12 per seat.\n\n- Guest access included\n- Cancel any time'},
    ]
    await update('claude:s2',{history:{entries},state:'idle',line:'Starter is €12 per seat',agent:'Claude · Personal'})
    await ui.wait(current+"==='Send the price comparison' && document.querySelectorAll('.simple-answer').length===2")
    await ui.wait("document.querySelector('.tw-status').innerText.includes('Ready for review')")
    assert.equal(await ui.evaluate("document.querySelectorAll('.task-status,.task-title,.task-agent-usage,.task-status-controls').length"),0)
    assert.match(await ui.evaluate("document.querySelector('.tw-toolbar').innerText"),/Windows PC[\s\S]*Claude · Personal/)
    assert.match(await ui.evaluate("document.querySelector('.tw-brief').textContent"),/guest access/)
    assert.equal(await ui.evaluate("document.querySelectorAll('.task-log .you-row').length"),1)
    await ui.capture('tasks-review')
    await ui.fill('.task-reply textarea','A draft to keep')
    await update('claude:s3',{state:'working',line:'Looking at changes'})
    await ui.wait(first+".title==='Write the release notes'")
    assert.equal(await ui.evaluate(current),'Send the price comparison')
    await update('claude:s2',{state:'working',history:{entries,progress:'Checking the monthly price'}})
    await ui.wait(first+".title==='Send the price comparison' && document.querySelector('.chat-progress')?.innerText.includes('monthly price')")
    await ui.evaluate("Promise.all([...document.querySelectorAll('[data-feed-key]')].flatMap(r=>r.getAnimations().map(a=>a.finished.catch(()=>{}))))")
    const motion = await ui.evaluate(`Array.from(document.querySelectorAll('.tw-ring[data-kind=working]')).map(mark=>{
      const [dots,arc] = mark.querySelectorAll('circle')
      const animation = arc.getAnimations()[0]
      if (!animation) return {animated:false}
      animation.pause()
      const frame = ms=>{
        animation.currentTime=ms
        return [dots,arc].map(node=>{const m=node.getScreenCTM();return [m.a,m.b,m.c,m.d,m.e,m.f]})
      }
      const frames=[frame(0),frame(350),frame(900)]
      animation.play()
      return {animated:true,fixed:frames.every(([d])=>d.join()==frames[0][0].join()),moving:frames[0][1].join()!=frames[1][1].join()}
    })`)
    assert.ok(motion.length>=3)
    for (const sample of motion) assert.deepEqual(sample,{animated:true,fixed:true,moving:true})
    await ui.capture('tasks-review-working')
    await update('claude:s3',{state:'idle',line:'Ready'})
    await ui.wait(first+".title==='Write the release notes' && "+first+".dataset.kind==='result'")
    await update('claude:s2',{line:'Checking one more thing',updatedAt:Date.now()})
    await ui.paint()
    assert.equal(await ui.evaluate(first+'.title'),'Write the release notes')
    await update('claude:s2',{state:'idle',history:{entries}})
    await ui.wait("!document.querySelector('.chat-progress') && !!document.querySelector('.tw-actions .tw-primary')")
    await ui.click('.tw-actions button','Mark as done')
    await ui.wait("document.querySelector('.tw-status b')?.innerText==='Done' && !document.querySelector('.task-reply')")
    await ui.click('.tw-toast button','Undo')
    await ui.wait("document.querySelector('.task-reply textarea')?.value==='A draft to keep'")
    assert.deepEqual((await ui.calls('setTodoDone')).map(call=>call.args[1]),[true,false])
    await ui.fill('.task-reply textarea','')
    await ui.click('.tw-mic','Voice input')
    await ui.wait("document.querySelector('.tw-mic')?.ariaPressed==='true'")
    assert.equal((await ui.calls('toggleDictation')).length,1)
    await row('Review the onboarding copy')
    await ui.wait(current+"==='Review the onboarding copy'")
    assert.equal(await ui.evaluate("!!document.querySelector('.tw-open-agent,.task-reply,.terminal-view')"),false)
    await ui.click('.tw-intro button','Edit task')
    await ui.fill('.tw-intro input','Review the updated copy')
    await ui.click('.tw-intro button','Save')
    await ui.wait(current+"==='Review the updated copy'")
    await ui.click('.tw-actions button','Start with an agent')
    assert.deepEqual((await ui.calls('openTaskBox')).at(-1).args[0].todo,{line:0,text:'Review the updated copy'})
    await ui.click('.tw-actions button','Remove Review the updated copy')
    await ui.click('.tw-actions button','Remove task')
    await ui.wait("document.querySelectorAll('.tw-row').length===5")
    await ui.fill('.todo-add input','Call the venue')
    await ui.click('.todo-add button','Add task')
    await ui.wait(current+"==='Call the venue'")
    await openDeviceTasks(ui)
    await ui.task('Clean the build folder')
    await ui.wait("document.querySelector('.task-title')?.innerText.includes('Clean the build folder')")
    assert.equal(await ui.evaluate("!!document.querySelector('.task-destination, .task-view:not(.away) .task-reply')"),false)
    await ui.wait("!!document.querySelector('.task-view:not(.away) [data-task-request=r2] .task-danger')")
    assert.deepEqual(await ui.calls('answerRunnerTask'),[],'visiting a pending agent leaves the decision to the user')
    await ui.task('Apply the staging plan')
    await ui.wait("document.querySelector('.task-view:not(.away) .task-command')?.textContent==='terraform apply -var-file=staging.tfvars'")
    assert.equal(await ui.evaluate("!!document.querySelector('.task-destination, .task-view:not(.away) .task-reply')"),false)
    assert.deepEqual(await ui.calls('reachAct'),[],'a remote session without a terminal still shows its request and waits')
    await openTaskList(ui)
    await ui.wait(current+"==='Call the venue'")
    await row('Send the price comparison')
    await ui.wait("document.querySelector('.tw-status b')?.innerText==='Ready for review'")
    ui.window.setContentSize(545,765)
    await ui.paint()
    await ui.capture('tasks-review-narrow')
    await ui.click('.tw-toolbar button','Back to Tasks')
    await ui.wait("document.querySelector('.tw-list').offsetWidth>0 && !document.querySelector('.tasks-detail').offsetWidth")
    await ui.capture('tasks-review-list')
    assert.deepEqual(ui.errors,[])
  } finally {ui.window.destroy()}
}
