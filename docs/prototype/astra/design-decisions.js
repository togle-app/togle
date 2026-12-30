// The business decisions behind Astra, each with the cases that show it.
//
// Product direction comes from the product owner. A build rule follows a public
// guide of the native app. An Astra proposal still needs approval, so its text
// says "would". Open questions are the cases of the type "open". They are read
// from the catalog and have no second text here.
//
// This file is public. Keep quotes, internal names, costs and targets out of it.
// It imports nothing, so cases.js and static-cases.mjs can use it freely.

export const pending='Pending decision'
export const decisionBases=[
 ['Product direction','Decided by the product owner.'],
 ['Build rule','From a public guide of the native app.'],
 ['Astra proposal','Suggested here. Needs approval.'],
 [pending,'Still open. Each has a rule for now.']
]
export const decisionTopics=[
 ['open','Needs an answer'],
 ['product','The product'],
 ['plans','Free and Pro'],
 ['agents','Agents and teams'],
 ['mail','Inbox and Calendar'],
 ['devices','Devices and approvals'],
 ['meetings','Meetings and privacy']
]

const direction=(topic,date,id,rule,reason,cases,replaces)=>({id,topic,basis:'Product direction',rule,reason,source:date,cases,replaces})
const built=(topic,source,id,rule,reason,cases)=>({id,topic,basis:'Build rule',rule,reason,source,cases})
const proposal=(topic,id,rule,reason,cases)=>({id,topic,basis:'Astra proposal',rule,reason,source:'',cases})

const records=[
 direction('product','28 December 2026','app-actions',
  'People can ask Geni or another assistant to set up Togle through an app API.',
  'Use the same actions and visible controls for people and assistants. Show whose account and computer each action affects.',
  ['control-setup','control-api','control-manual']),
 direction('agents','28 December 2026','simple-sessions',
  'Sessions group themselves by folder. A linked task needs no extra icon in the list.',
  'Start a session in any folder. Keep the provider, profile and status easy to identify. Open the task from its session.',
  ['terminal-launch','control-setup'],'pinning folders in Sessions'),
 proposal('devices','local-app-review',
  'An assistant would propose changes for the owner to review locally.',
  'Return only the scoped result. Keep provider sign-ins and confirmation outside agent control. Repeating one request cannot start another run.',
  ['control-limits','control-draft','control-contract']),
 proposal('product','overview',
  'Today would show the work that needs you across accounts and computers.',
  'Count active sessions once. Expand an account to see the original session, computer and any shared profile or allowance. Hide private usage and never treat a mailbox as a CLI identity.',
  ['roadmap-overview','terminal-profiles','roadmap-recent']),
 proposal('product','thread-reminders',
  'A progress reply would keep one follow-up on the original conversation.',
  'The review can suggest a same-day reminder. Change or dismiss it without changing a task. Keep two requests from the same person separate. A new result updates the existing item.',
  ['roadmap-thread','roadmap-demo','roadmap-meeting']),
 proposal('product','scoped-results',
  'A check would answer one request for a specific environment and version.',
  'Retain the original question, source, project, file version and time. Recheck before posting. The recipient, title and number of passing tests cannot establish a match. A request for a check is still open until the evidence arrives.',
  ['roadmap-issue','roadmap-local','roadmap-meeting']),
 proposal('product','check-recovery',
  'An interrupted check would keep the request and draft open.',
  'A check occupies one session. A first or changed result requires comparing any existing draft. A follow-up prompt keeps the result. Sending a final answer frees the session.',
  ['roadmap-progress','roadmap-demo','roadmap-issue']),
 proposal('product','check-attention',
  'Today would show the latest unresolved decision once.',
  'A question, failure or forced restart needs attention until the person acts. A later notice can reopen the same request. An intentional Stop leaves the check stopped and holds queued messages until the person continues.',
  ['roadmap-stop','roadmap-triage','roadmap-restart']),
 proposal('plans','last-result',
  'An optional hosted copy would keep one later result for an approved phone.',
  'Compare the same reminder with and without a later report. Keep the feature out of the plan until people show a recurring need. Expiry, deletion and access require separate review.',
  ['roadmap-away','decisions-buyer']),

 proposal('product','job-first',
  'A release update would work without connecting the company inbox.',
  'Offer an editable status supported by the specific checks. The user decides where it can go. A copy action never sends mail or changes work accounts.',
  ['roadmap-builds','roadmap-promise']),
 proposal('agents','project-guidance',
  'Agents would use shared AGENTS.md guidance from their own checkout.',
  'Inspect provider rules and overrides. Preserve existing notes and review any edit. A file cannot change sign-in or command approvals.',
  ['roadmap-rules','roadmap-override','roadmap-changed']),
 proposal('agents','continue-owner',
  'A handoff would reserve the next Togle turn until resolved or withdrawn.',
  'Resume the original when safe or confirm a bounded handoff. Keep the original terminal and draft. A missed reset needs a new decision. Take work back without a receipt. Isolate later edits and check for changes from other programs.',
  ['roadmap-next','roadmap-move','roadmap-takeback']),
 proposal('agents','review-isolation',
  'An independent review would apply to just one repository and revision.',
  'Record which build and environment each result covers. A changed component requires a new check. Simulated device checks cannot establish hardware support.',
  ['roadmap-builds','roadmap-next']),
 proposal('product','private-excerpt',
  'Private questions would use only the selected excerpt.',
  'Show which matching account and profile the question uses. Keep team drafts intact. Posting an edited note needs an explicit action. A scratch question can become a personal task without linking a project.',
  ['roadmap-private','roadmap-quick']),
 proposal('devices','pair-review',
  'Finding a device would start a review with sharing off.',
  'Each device computes its own comparison code from both keys. Name the proposed access. Keep the same grants when a direct connection falls back to the relay.',
  ['roadmap-device','devices-mismatch']),
 proposal('agents','one-screen',
  'Chat, Terminal and local scripts would refer to a single session.',
  'Show Chat only for supported transcripts. A script cannot answer an approval.',
  ['roadmap-views','roadmap-scripts']),
 direction('product','23 December 2026','native-terminal',
  'Togle replaces the terminal, with a native app on every platform.',
  'Each session keeps its terminal, working folder and account in the app.',
  ['terminal-launch','platform-native']),
 direction('product','28 December 2026','terminal-in-app',
  'The terminal stays in the app, and scripts use the command line.',
  'Each agent keeps its own CLI in a terminal tab of its session.',
  ['terminal-split','decisions-performance'],'a separate full-screen terminal interface'),
 direction('product','23 December 2026','first-task',
  'You can start work before any setup.',
  'Togle finds the agent tools and accounts on the computer. Geni asks when a task needs a connection.',
  ['setup-ask','setup-skip','setup-work']),
 direction('product','docs/prototype/astra/README.md','everyday-geni',
  'Everyday Geni uses an agent you already have.',
  'It runs on the account of a CLI on your computer. Only live help in a meeting needs a connected AI account.',
  ['chat-cli','live-account']),
 direction('product','27 December 2026','attention',
  'Togle asks for you only when work needs a person.',
  'A session whose command still runs says Waiting and asks for nothing. An archived session stays quiet too.',
  ['tasks-inbox','notices-read']),
 direction('product','25 December 2026','quiet-agents',
  'Background agents stay out of sight until you need one.',
  'They never join your list of sessions. A failed check has a button that opens its agent.',
  ['tools-email-terminal','routing-accounts']),
 direction('product','24 December 2026','design-source',
  'The native apps follow this design.',
  'The preview runs on sample data. Each platform still needs its own tests.',
  ['platform-parity','decisions-launch']),

 direction('plans','25 December 2026','local-free',
  'Work on your own computers is free and has no limit.',
  'Free covers sessions, accounts, tasks, schedules, Inbox, Calendar, notes, history and servers you run yourself.',
  ['plans-free','plans-guest','decisions-self-host']),
 direction('plans','25 December 2026','team-free',
  'Agents can work together on Free.',
  'Between computers they need a connection. The one through Togle’s relay is part of Pro.',
  ['room-handoff','plans-remote','decisions-self-host']),
 direction('plans','25 December 2026','pro-scope',
  'Pro adds services that Togle runs, private live answers and Studio.',
  'The services are remote access through Togle’s relay and a copy of scheduled reports. Your agents and AI accounts keep their own prices.',
  ['plans-pro','plans-live','plans-studio']),
 direction('plans','25 December 2026','pro-offer',
  'Togle offers Pro only when you ask for a paid function.',
  'Declining changes nothing in your local sessions.',
  ['plans-remote','plans-request']),
 direction('plans','25 December 2026','pro-waitlist',
  'Pro has a waitlist and no checkout yet.',
  'Joining the list keeps the account on Free. Billing opens when the product owner decides.',
  ['plans-waitlist','decisions-pricing']),
 direction('plans','25 December 2026','pro-ends',
  'Local work stays when Pro ends.',
  'Sessions, drafts, reports and history remain. Remote access through Togle and new report copies stop.',
  ['plans-cancel','plans-expired','plans-outage']),
 direction('plans','25 December 2026','repository-checks',
  'Your own agent checks your repository.',
  'It uses the access it already has, on a computer that is awake. Without a fresh report the status stays unverified.',
  ['plans-monitor','plans-local','follow-scope'],'GitHub monitoring hosted by Togle'),
 proposal('plans','pro-price',
  'Pro would cost $8 USD per person each month.',
  'A paid pilot has to confirm the price first. Annual billing is deferred.',
  ['decisions-pricing','plans-pro']),
 proposal('plans','report-copy',
  'The copy of scheduled reports would start off.',
  'It would leave out private meeting notes, keys and terminal output.',
  ['plans-sync','plans-restore']),

 direction('agents','28 December 2026','agent-talk',
  'Workspace agents can message one another without a permission step.',
  'Use a name or % to address an agent on a connected computer. Different folders and profiles are fine. A message shares only the request and its reply.',
  ['terminal-talk','terminal-project','terminal-scope'],'Works with and the requirement to share a project or use a mention'),
 direction('agents','28 December 2026','mention',
  'Type % in a terminal to find an agent, a project or a profile.',
  'The search covers your paired devices and inserts a name such as #Studio\\Reviewer. You can select, delete and replace the text as usual.',
  ['terminal-mention','terminal-edit']),
 direction('agents','29 December 2026','no-lost-message',
  'Keep every accepted message until it is answered or explicitly closed.',
  'Save before reporting success. Preserve each original through restarts, disconnected computers and simultaneous sends. Keep the draft if saving fails. Tell the sender when delivery cannot be verified.',
  ['terminal-race','terminal-recovery','terminal-pickup']),
 direction('agents','29 December 2026','rooms',
  'Describe a team in plain language. Review its members, roles and levels.',
  'Each team keeps its chat. Togle drafts detailed instructions for every agent. You can inspect and edit them. The same session can lead one team and review another with different instructions and levels.',
  ['room-describe','room-memberships','room-roles'],'Rooms with a role label and one level across all teams'),
 direction('agents','29 December 2026','team-models',
  'Choose the model and effort automatically, by preset or manually for each agent.',
  'One team default covers every member without an override. A custom choice belongs to that agent in that team. Preview the choices before anyone starts.',
  ['room-models','room-memberships','goals-instructions']),
 proposal('agents','team-entry',
  'Teams, sessions, Today and Geni would share one team editor.',
  'Use one editable sheet. Offer a matching team first. Creating a roster can be separate from sending the goal. A fix with independent review stays a team template with its own evidence.',
  ['room-session','room-geni','room-reuse']),
 proposal('agents','team-outcome',
  'Togle would ask about uncertain names once and show one answer from the lead.',
  'Resolve uncertain names before starting. Keep agent messages folded under the goal. A receipt only means the request arrived. Report problems in the lead’s answer and claim success only for the checks that passed for this goal.',
  ['room-first-team','room-choose','room-negative']),
 proposal('agents','team-responder',
  'Togle would keep the team’s lead when a request names the other members.',
  'If one team fits, offer it with the original request intact. Keep its lead when a worker is left out. Review an unknown name or a new lead before sending. When asked for advice first, the lead uses it in both assignments and reports any missing results.',
  ['room-inbox','room-inbox-remote','room-reuse']),
 proposal('agents','team-proposals',
  'A worker would be able to propose a change while you keep command approval on manual.',
  'Giving the team a goal would let the lead share a text sample for one proposed edit. The change would appear with the result. Writing a file still requires permission for that project. If the task stops or a private prompt interrupts it, the original permission ends. Retrying the same proposal keeps a single copy.',
  ['room-inbox','room-yolo','terminal-leader']),
 direction('agents','27 December 2026','room-ask',
  'Type @ to ask a member of a team.',
  'Other messages can stay notes. A default responder is optional and belongs to the team settings.',
  ['room-mention','room-note']),
 direction('agents','28 December 2026','message-limit',
  'Conversations can continue past eight messages without asking you to intervene.',
  'A busy agent keeps the next request in order. You can pause an exchange or cancel a waiting message.',
  ['terminal-race','room-handoff','terminal-offline-talk'],'the fixed limit of eight messages'),
 direction('agents','28 December 2026','room-talk',
  'A team determines who can read its posts.',
  'A mention selects the member to answer. Ordinary agents can also talk directly. Only the people and agents in a conversation see its history.',
  ['room-approval','room-invite','room-remote']),
 direction('agents','29 December 2026','agent-levels',
  'Level 0 is highest. Work can go only to a larger number.',
  'Level 0 can assign work directly to 1 or 2. Level 1 can assign work to 2. Peers can discuss. Questions and results can travel back up. Each handoff uses the sender’s own level, even with the leader’s task permissions.',
  ['terminal-levels','terminal-leader','room-handoff']),
 proposal('agents','agent-level-defaults',
  'Manually added members would start at Level 1. A suggested team can propose a leader.',
  'Only you can edit levels. Without a shared team, agents can discuss. The leader answers by default. When several leaders have Level 0, choose who replies. Hold an assignment only if the new order prevents it. Keep existing replies.',
  ['terminal-levels','room-roles']),
 direction('agents','29 December 2026','agent-requests',
  'Give the leader one goal. Its team inherits the task and its permission settings.',
  'The leader assigns work to agents with larger numbers, answers questions and reports back. A worker keeps its own level. No direct assignment to a worker is required. Personal sessions, credentials and unrelated approvals stay separate.',
  ['terminal-leader','terminal-talk','room-yolo'],'workers needing a prior assignment or using their own approval mode for delegated work'),
 proposal('agents','provider-login',
  'Each provider would keep its own sign-in and credentials.',
  'Togle would run the unmodified CLI. A separate service using the Agent SDK would use API billing or a provider-approved integration. A sign-in for identity alone would never imply permission to use a subscription.',
  ['control-login','control-profiles','terminal-feasibility']),
 proposal('agents','profile-identity',
  'Each computer’s profile would remain selectable even with the same login.',
  'Use a name, CLI and computer. Show an email and workspace when available and permitted. A matching address alone would never merge two profiles or move a request.',
  ['terminal-profiles','terminal-identity','terminal-project']),
 direction('agents','29 December 2026','continue-after-update',
  'After an update, show Continue even before the first turn.',
  'A Togle session can receive work before Codex saves a conversation. Continue keeps its identity, profile, folder and waiting messages. Each session reopens independently.',
  ['terminal-continue','terminal-restore','preferences-update']),
 proposal('agents','continue-verified-history',
  'Continue would reconnect a completed task to its original conversation.',
  'When a provider history entry and a task describe the same work, Togle would verify the match before opening the original session. If several match or another session contains independent work, preserve both histories and explain why.',
  ['terminal-recover','terminal-ambiguous','terminal-restore']),
 proposal('agents','session-fork',
  'A fork would keep its own history, even if it inherited the original name.',
  'Open a saved fork directly in read-only mode. Link to the original by verified thread, account, profile and computer. Never infer access from a matching name. Show only actions available for that exact conversation.',
  ['terminal-fork','terminal-recover','terminal-ambiguous']),
 proposal('agents','session-resume',
  'An agent would read new messages without restarting a stopped task.',
  'An explicit Stop holds new reads until Continue or the next human prompt. An approval, an empty Enter or a draft cannot release them. A closed session waits for its owner. An idle signal or old interruption must not freeze fresh requests.',
  ['terminal-reopen','terminal-paused','terminal-human-resume']),
 direction('agents','29 December 2026','agent-channel',
  'Agent messages never type reminders into your terminal.',
  'Keep requests in the session mailbox. A supported session can check automatically. Otherwise, show one waiting count until it checks. Only the intended agent’s acknowledgement or reply confirms receipt.',
  ['terminal-incoming','terminal-mailbox','terminal-providers']),
 built('agents','native/README.md · docs/agents-on-this-computer.md','session-update',
  'Reopening only the desktop can leave the earlier session host running.',
  'An ordinary window restart keeps live sessions. Show the active host and desktop separately. The host controls the agent tools loaded on the next session start.',
  ['preferences-update','terminal-update','terminal-feasibility']),
 direction('agents','29 December 2026','dev-restart',
  'An explicit Windows Dev update closes old processes without a second approval.',
  'Show the impact before the action. Check the package before stopping jobs. An independent updater must survive shutdown and verify both active versions. A check alone never closes a terminal.',
  ['preferences-update','terminal-update']),
 proposal('agents','waiting-reason',
  'A queued message would say what it is waiting for.',
  'Read the reason from the receiving host. Keep terminal contents private. Resume the saved original when it is safe. Never treat an idle indicator as a receipt.',
  ['terminal-stalled','terminal-idle','terminal-unconfirmed']),
 proposal('agents','message-order',
  'Each session would take one message at a time, yours first.',
  'Agents would follow in the order they arrived. Nothing would touch a draft that you are still typing.',
  ['terminal-race','terminal-busy','room-draft']),
 proposal('agents','message-receipt',
  'Togle would check a missing receipt before it sends a message again.',
  'A tool can lose its response. Keep the message waiting until the original session confirms it. Resume automatically only with proof it is safe. An uncertain outcome gets one review in Today.',
  ['terminal-pickup','terminal-unconfirmed','terminal-late-reply']),
 proposal('agents','talk-stop',
  'An undelivered message would stay available to its sender.',
  'Cancelling one request leaves others alone. After a confirmed withdrawal, copy the words into a draft. A new session with the old name cannot inherit the message.',
  ['terminal-offline-talk','terminal-busy','terminal-withdrawn']),
 proposal('product','verified-work',
  'One customer request would stay connected to the work and the final answer.',
  'A person could see the fix, its independent review and the staging result for the same build. A private brief would use only selected sources. Meeting notes would stay out of the reply.',
  ['roadmap-promise','roadmap-now','roadmap-next']),
 proposal('agents','patch-review',
  'You would review a patch beside its task.',
  'The view would name the file, revision, computer and test results. Nothing would be published.',
  ['follow-changes','follow-revision']),
 proposal('agents','goals',
  'A goal would pair the work with an independent review.',
  'You would approve the instructions for both agents before anything starts.',
  ['goals-fix','goals-independent','goals-instructions']),
 proposal('agents','task-queue',
  'Geni would work through tasks one at a time.',
  'It would stop at your usage reserve and leave personal reminders alone.',
  ['checks-queue','checks-low','checks-permission']),
 proposal('agents','schedules',
  'One sentence would create a schedule.',
  'Geni would ask only for a missing time, computer or account.',
  ['jobs-phone','jobs-review']),

 direction('mail','23 December 2026','one-inbox',
  'Inbox and Calendar bring all your accounts together.',
  'Tasks and agents can still belong to one device.',
  ['inbox-filter','calendar-availability','tasks-personal']),
 direction('mail','23 December 2026','account-agent',
  'Inbox and Calendar each have one agent per account and one coordinator for all of them.',
  'The account agents stay out of your project sessions. You can still open each one directly.',
  ['routing-inbox','routing-calendar','routing-direct-inbox']),
 proposal('mail','reviewed-messages',
  'Every reply and invitation would wait for your review.',
  'Background checks in the native app only read today, so sending still has to be built.',
  ['inbox-send','calendar-invite','boundaries-source']),
 proposal('mail','promise',
  'A promise would stay open until you send the final answer.',
  'A progress reply or a stopped check would leave it on Today.',
  ['follow-progress','follow-stop','follow-missing']),
 proposal('mail','reminder',
  'Togle would remind you once before a deadline.',
  'The reminder would show the last confirmed result, even with the release computer offline.',
  ['follow-reminder','follow-deadline']),
 proposal('mail','evidence',
  'Each result would name its revision, environment and time.',
  'A passing staging check would never confirm production.',
  ['follow-revision','goals-refresh','plans-monitor']),
 proposal('mail','mailbox',
  'You would see which mailbox an agent reads and could change it.',
  'A new mailbox would need one successful check. Until then the current one stays.',
  ['tools-codex-email','tools-mailbox-switch']),
 proposal('mail','account-history',
  'Every button for an account agent would open the same conversation.',
  'A replacement would start empty, and earlier questions would stay readable on the first computer.',
  ['tools-history','tools-previous']),

 built('devices','README.md','one-computer',
  'One computer needs no Togle account.',
  'Connecting devices needs one. A phone or a second computer is optional.',
  ['devices-solo','plans-guest']),
 built('devices','docs/reach.md','device-access',
  'Each computer decides what every other device may do.',
  'A paired device can read shared sessions. Replies, terminal input and Inbox each have their own switch.',
  ['devices-phone','devices-grants','devices-remove']),
 built('devices','docs/chat-standard.md','approval',
  'Only the current request can be approved.',
  'If the command or the access has changed, the computer that runs it refuses the answer.',
  ['commands-race','commands-revoke']),
 built('devices','docs/agents-on-this-computer.md · docs/reach.md','yolo',
  'YOLO approves commands for one session.',
  'A phone needs its own permission for the switch. Questions and sign-ins still wait for you.',
  ['yolo-pending','yolo-phone','yolo-question']),
 built('devices','docs/reach.md','relay',
  'Togle’s relay can’t read the messages it passes on.',
  'It knows the account, its devices and which of them are online.',
  ['platform-relay','decisions-failure']),

 direction('meetings','25 December 2026','meeting-notes',
  'Meeting notes, transcripts and recaps are free.',
  'They work without a connected live AI account.',
  ['plans-notes','live-follow-up']),
 built('meetings','docs/device-group.md','live-help',
  'Live help in a meeting stays on the desktop.',
  'Audio, capture and private answers never run on the phone.',
  ['live-privacy','live-record']),
 built('meetings','docs/geni.md · docs/device-group.md','meeting-brief',
  'A meeting brief stays private until you share it.',
  'Each new brief needs a new decision before a phone can read it.',
  ['prep-share','prep-refresh','decisions-privacy'])
]

// Cases that help to answer an open question.
const background={
 'decisions-pricing':['plans-pro'],
 'decisions-launch':['platform-native','studio-hardware'],
 'decisions-privacy':['live-record','prep-share'],
 'decisions-failure':['platform-relay','terminal-recovery'],
 'decisions-input':['terminal-edit','terminal-race'],
 'decisions-lapse':['plans-outage','plans-cancel'],
 'decisions-self-host':['devices-add','devices-scope'],
 'decisions-performance':['platform-graphics'],
 'decisions-mobile':['plans-remote','devices-phone']
}
export const decisionLinks=[...records.flatMap(r=>r.cases),...Object.entries(background).flat(2)]

export function decisionRecords(cases){
 const find=id=>cases.find(c=>c.id===id)
 const known=ids=>ids.map(find).filter(Boolean)
 const open=cases.filter(c=>c.type==='open').map(c=>({
  id:c.id,topic:'open',basis:pending,rule:c.title,reason:c.outcome,source:'',cases:[c,...known(background[c.id]||[])]}))
 return [...open,...records.map(r=>({...r,cases:known(r.cases)}))]
}
export function searchDecisions(list,query='',basis=''){
 const words=query.trim().toLowerCase().split(/\s+/)
 return list.filter(d=>{
  if(basis&&basis!==d.basis)return false
  const text=[d.id,d.rule,d.reason,d.basis,d.source,d.replaces,decisionTopics.find(t=>t[0]===d.topic)[1],
   ...d.cases.map(c=>c.title)].join(' ').toLowerCase()
  return words.every(word=>text.includes(word))
 })
}
// The decisions that a case page refers to. An open question never lists itself.
export const decisionsFor=(list,id)=>list.filter(d=>d.id!==id&&d.cases.some(c=>c.id===id))
export const decisionOrigin=d=>[
 d.basis==='Product direction'&&/^\d/.test(d.source)?'Decided '+d.source:d.source,
 d.replaces&&'Replaces '+d.replaces
].filter(Boolean).join(' · ')

const total=list=>decisionBases.map(([name])=>list.filter(d=>d.basis===name).length+' × '+name).join(' · ')
const grouped=list=>decisionTopics.map(([key,title])=>[title,list.filter(d=>d.topic===key)]).filter(([,items])=>items.length)

export function decisionText(cases){
 const list=decisionRecords(cases)
 const lines=['## Product decisions','',total(list),'']
 for(const [title,items] of grouped(list)){
  lines.push('### '+title,'')
  for(const d of items){
   const origin=decisionOrigin(d)
   lines.push('- **'+d.rule+'** '+(d.basis===pending?'Until decided: ':'')+d.reason+'  ',
    '  '+d.basis+(origin?' · '+origin:'')+' · #cases/rules/'+d.id+' · Cases: '+d.cases.map(c=>'#cases/'+c.id).join(', '))
  }
  lines.push('')
 }
 return lines.join('\n')
}
export function decisionHTML(cases){
 const list=decisionRecords(cases)
 const safe=text=>text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')
 return ['<section><h2>Product decisions</h2><p>'+total(list)+'</p>',
  ...grouped(list).map(([title,items])=>'<h3>'+title+'</h3><ul>'+items.map(d=>{
   const origin=decisionOrigin(d)
   return '<li id="decision-'+d.id+'"><strong>'+safe(d.rule)+'</strong> '+(d.basis===pending?'Until decided: ':'')+safe(d.reason)+
    '<br><small>'+d.basis+(origin?' · '+safe(origin):'')+' · '+
    d.cases.map(c=>'<a href="#record-'+c.id+'">'+safe(c.title)+'</a>').join(' · ')+'</small></li>'
  }).join('')+'</ul>'),'</section>'].join('\n')
}
