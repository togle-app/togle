import { dinnerKey, releaseKey, volunteerKey } from './task-records.mjs'

// Keep the transcript on the same simulated runner the existing terminal uses.
// Both review frames can see an update, but only one timer advances a turn.
export function installTaskExamples(preview,api,fixture,shareTasks) {
  const now=Date.now()
  let messageId=4000
  const msg=(kind,text)=>({kind,text,id:++messageId,at:Date.now()})
  fixture.setTask(dinnerKey,{
    state:'idle',line:'€52 per person',updatedAt:now-3*60000,
    log:[
      msg('you','Find a private room for 14 people near the office next Friday.'),
      msg('agent','Juniper, Linden and Alba have private rooms available on Friday.'),
      msg('you','Can we stay under €60 per person?'),
      msg('agent','Yes. **Juniper** is **€52 per person**. Dinner for 14 is €728, leaving €112 for drinks.\n\n- 5-minute walk from the office\n- Private room at 7 pm, no extra fee\n- Vegetarian options included\n\nI haven’t booked anything yet.')
    ]
  })
  fixture.setTask(releaseKey,{
    state:'working',updatedAt:now-6*60000,line:'Checking what changed',
    log:[msg('you','Write a short update about this week’s improvements for customers.')]
  })
  const question='Which page first?'
  fixture.setTask(volunteerKey,{
    state:'waiting',updatedAt:now-14*60000,line:question,
    pending:[{id:'contrast',kind:'question',questions:[{id:'page',text:question,options:['Sign-up form','Home page'],free:true}]}],
    log:[msg('you','Check that our volunteer site is easy to read in dark mode.')]
  })
  fixture.setTask('claude:storefront',{updatedAt:now-21*60000,progress:'Checking report dates',
    log:[msg('you','Check that exports use the time zone in the workspace settings.')]})
  const turns=new Map()
  async function step(key,token,progress,answer) {
    const {task,log}=await api.runnerDetail(key)
    if (turns.get(key)!==token || task.state!=='working' || task.pending?.length) return
    if (answer) {
      fixture.setTask(key,{state:'idle',line:progress,updatedAt:Date.now(),
        log:[...log,msg('agent',answer)]})
      turns.delete(key)
    } else fixture.setTask(key,{line:progress})
  }
  function finish(key,summary,answer) {
    const token=++messageId
    turns.set(key,token)
    setTimeout(()=>void step(key,token,key===releaseKey?'Checking the final wording':'Preparing a reply…'),2200)
    setTimeout(()=>void step(key,token,summary,answer),4800)
  }
  preview.reviewProgress=key=>{
    if(key===releaseKey && !turns.has(key) && preview.get().tasks?.find(t=>t.key===key)?.state==='working')
      finish(key,'Draft ready','Here’s the customer update.\n\n**Finding your work is easier.** You can now search for a task on any connected computer and pick up right where you left off.')
  }
  preview.replyToTask=async(key,text,request)=>{
    const {task,log}=await api.runnerDetail(key)
    const pending=task.pending?.[0]
    if (request!==pending?.id || pending && pending.kind!=='question') throw Error('The request has changed. Check the latest update.')
    if (pending) {
      await api.replyRunnerTask(key,pending.id,text)
      fixture.setTask(key,{log:[...log,msg('agent',pending.questions[0].text),msg('you',text)]})
    } else await api.sendToRunnerTask(key,text)
    fixture.setTask(key,{line:'Working on your reply…',updatedAt:Date.now()})
    if(key===dinnerKey)finish(key,'Draft ready','Here’s a note you can share. “Let’s meet at Juniper next Friday at 7 pm. The menu is €52 per person, with vegetarian options.”\n\nNothing has been sent or booked.')
    else if(key===volunteerKey)finish(key,'Review complete','The '+(text.toLowerCase().includes('home')?'home page':'sign-up form')+' is easy to read. I’d make the link below the main button a little brighter.')
    else if(key==='codex:exports')finish(key,'Export checked','The example uses the workspace time zone. The dates now match the report.')
    else finish(key,'Update ready','I’ve finished reviewing **'+task.title+'**. The draft is ready for you to check.')
    await shareTasks()
  }
}
