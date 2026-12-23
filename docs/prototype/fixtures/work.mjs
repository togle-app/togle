// Fictional records. Displaying two profiles together conveys no access between them.
// Each session is bound to its own device and CLI profile, even in a shared folder.
export const profiles={
  team:{name:'Work',agent:'Codex',device:'work',runner:'codex',host:'Work laptop'},
  own:{name:'Personal',agent:'Codex',device:'work',runner:'codex-p-10000000000000000001',host:'Work laptop'},
  build:{name:'Work',agent:'Claude Code',device:'work',runner:'claude',host:'Work laptop'},
  office:{name:'Work',agent:'Codex',device:'mac',runner:'codex',host:'Office Mac'},
  support:{name:'Support',agent:'Codex',device:'work',runner:'codex-p-20000000000000000002',host:'Work laptop'},
  releases:{name:'Releases',agent:'Claude Code',device:'work',runner:'claude-p-30000000000000000003',host:'Work laptop'}
}

export function targetOf(profile) {
  return (profile.device==='work'?'local':profile.device)+'/'+profile.runner
}

export const profileFor=target=>Object.values(profiles).find(p=>targetOf(p)===target)

export function profileEntries({accountCase,accounts}) {
  return Object.entries(profiles).filter(([,profile])=>{
    if (!accountCase) return true
    if (profile.device==='mac' && accountCase!=='multiple-accounts') return false
    return accounts?.[profile.name]===profile.agent
  })
}

// Keys are provider / tenant or repository / native ID. A ticket's display key
// and a conversation's subject can change without breaking their links.
export const sources={
  'jira/storefront/721':{
    kind:'issue',profile:'team',service:'Jira',key:'EXP-42',status:'In progress',
    title:'Fix time zones in CSV exports',
    body:'Export dates should follow the workspace time zone. Check the fallback for workspaces without one.'
  },
  'github/volunteer-site/18':{
    kind:'issue',profile:'own',service:'GitHub',key:'#18',status:'Open',
    title:'Review dark mode on the volunteer site',
    body:'Check that the sign-up form is readable in dark mode before merging.'
  },
  'slack/storefront/947':{
    kind:'message',profile:'team',service:'Slack',from:'Maya',channel:'#storefront',
    title:'Which time zone should exports use?',
    body:'For EXP-42, do we use the viewer’s time zone or the one saved on the workspace?'
  },
  'mail/volunteers/18':{
    kind:'message',profile:'own',service:'Email',from:'Sam',
    title:'Confirm the head count for Saturday',
    body:'Can you send the final dinner count by 6 PM? I’ll reserve the table.'
  },
  'mail/storefront/193':{
    kind:'message',profile:'team',service:'Email',from:'Maya',
    title:'Can the export ship on Friday?',
    body:'Can we ship the CSV export on Friday? I need to update the customer by 3 PM. Are the date checks done?'
  },
  'mail/storefront/188':{
    kind:'message',profile:'team',service:'Email',from:'Leo',
    title:'Review the sign-in changes',
    body:'Could you take a look at PR #218? I changed how we handle an expired sign-in link.'
  },
  'mail/support/284':{
    kind:'message',profile:'support',service:'Email',from:'Ana',
    title:'Export examples from customers',
    body:'Two customers reported dates shifting by one day. Can we send a corrected sample before rollout?'
  },
  'mail/releases/517':{
    kind:'message',profile:'releases',service:'Email',from:'Nina',
    title:'Friday release window',
    body:'Friday’s release window is reserved. Please send the test result before the final sign-off.'
  },
  '000000000000000000000394':{
    kind:'meeting',profile:'team',service:'Meeting',title:'Export sync',time:'Yesterday · 3 PM',
    body:'Use the workspace time zone for exports. Fall back to UTC when none is set. Maya will confirm the release date.'
  },
  '000000000000000000000395':{
    kind:'meeting',profile:'team',service:'Meeting',title:'Export design review',time:'Today · 10 AM',
    body:'Decide whether the CSV export can ship on Friday. Maya needs an update before her customer call.'
  },
  '000000000000000000000092':{
    kind:'meeting',profile:'own',service:'Meeting',title:'Volunteer planning',time:'Today · 6 PM',
    body:'Bring the venue shortlist. Sam will review the options with the group.'
  },
  'session/work/claude:storefront':{
    kind:'session',profile:'build',key:'claude:storefront',title:'Storefront',
    line:'Testing the UTC fallback for EXP-42',folder:'~/code/storefront'
  },
  'session/work/codex-p-10000000000000000001:volunteer':{
    kind:'session',profile:'own',key:'codex-p-10000000000000000001:volunteer',title:'Volunteer site',
    line:'Reviewing dark mode for #18',folder:'~/code/volunteer-site'
  },
  'session/work/codex:exports':{
    kind:'session',profile:'team',key:'codex:exports',title:'Export API',folder:'~/code/api-server',age:4,
    line:'CSV and JSON now use the same time zone. The public API is unchanged.'
  },
  'session/work/claude:regression':{
    kind:'session',profile:'build',key:'claude:regression',title:'Date regression tests',folder:'~/code/storefront',age:7,
    line:'Berlin and New York passed the midnight check. One case without a workspace time zone remains.'
  },
  'session/work/codex:rollout':{
    kind:'session',profile:'team',key:'codex:rollout',title:'Release checklist',folder:'~/code/deploy',age:25,state:'idle',
    line:'Roll out to the pilot stores first. The feature flag can turn off CSV changes independently.'
  },
  'session/work/claude:checkout':{
    kind:'session',profile:'build',key:'claude:checkout',title:'Checkout performance',folder:'~/code/storefront',age:54,state:'idle',
    line:'The slower checkout requests came from a second inventory lookup.'
  },
  'session/work/codex:analytics':{
    kind:'session',profile:'team',key:'codex:analytics',title:'Reporting dashboard',folder:'~/code/analytics',age:76,state:'idle',
    line:'The monthly dashboard groups orders by the workspace time zone.'
  },
  'session/work/codex-p-10000000000000000001:rsvp':{
    kind:'session',profile:'own',key:'codex-p-10000000000000000001:rsvp',title:'Dinner RSVPs',
    line:'Four people still need to reply before the venue gets the final head count.',folder:'~/code/volunteer-site',age:41,state:'idle'
  }
}
export const entries=kind=>Object.entries(sources).filter(([,row])=>row.kind===kind)
export const sessionFor=key=>entries('session').find(([,row])=>row.key===key)
export const initialWork={
  tasks:[
    {id:'export',source:'jira/storefront/721',related:['slack/storefront/947','mail/storefront/193','000000000000000000000394','session/work/claude:storefront']},
    {id:'review',source:'github/volunteer-site/18',related:['session/work/codex-p-10000000000000000001:volunteer']}
  ],
  handled:[]
}
export function linkedTask(work,id) {
  return work.tasks.find(task=>task.source===id || task.related.includes(id))
}

// Recheck the shared snapshot at click time. Either device may have acted
// since the row was drawn. Repeating a request never reopens a completed task.
export function changeWork(work,action) {
  const {type,id}=action
  if (type==='make') {
    if (sources[id]?.kind!=='message' && sources[id]?.kind!=='meeting') throw Error('Unknown follow-up')
    if (linkedTask(work,id)) return work
    const task={id:'follow-up/'+id,source:id,related:[]}
    if (sources[id].kind==='meeting' && action.followUp) task.followUp=action.followUp
    return {...work,tasks:[...work.tasks,task]}
  }
  if (type==='done' && work.tasks.some(task=>task.id===id)) {
    return {...work,tasks:work.tasks.map(task=>task.id===id ? {...task,done:action.value} : task)}
  }
  if (type==='handled' && ['message','issue'].includes(sources[id]?.kind)) {
    const other=work.handled.filter(key=>key!==id)
    return {...work,handled:action.value?[...other,id]:other}
  }
  throw Error('Unsupported local action')
}
