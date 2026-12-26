import React,{useState} from 'react'
import {Btn,I,Orb} from './ui'
const trials=[
 ['branch','Coordinate two computers','Geni sessions','Choose Assign work, review the two messages and send them. Compare Received with Queued. In the Release checks terminal run pnpm test, then return to Friday release to see the updated receipt.','coordinate','desk'],
 ['geniSpark','Choose who Geni can message','New session','Select Geni and add at least one child. Start a new agent or reuse an existing one. Set each child’s access. The same choices are available when converting a running agent.','new-geni','desk'],
 ['history','Find a conversation','Ask Geni → Sessions','Choose Inbox or Calendar, then pin a conversation. Return to the Geni tab to find the pin. Open it beside your work. Live keeps private questions with the finished call on desktop.','sessions','desk'],
 ['mail','Keep each reply in its own chat','Inbox','Start a reply with Geni. Pin the conversation, switch to another email and ask Geni a question about it. Choose Sessions in the Geni panel to find both conversations.','inbox','desk'],
 ['mic','Keep live questions private','Live meeting','Connect the sample account, start support and ask a question. Finish the call and compare Private session with the shared calendar recap.','live-setup','desk'],
 ['branch','Repair a failed release','Failed release check','Choose Plan a fix. Review who will implement and who will check the change. Start the plan, pause it from the phone, then resume and inspect the result on Remote PC.','failed','both'],
 ['geniSpark','Give two agents a goal','Today','Choose Plan a goal. Ask for a checkout layout fix. Use Customize plan to swap the two agents or start with the suggested plan. Open each task from View plan before marking the result done.','today','desk'],
 ['mail','Catch an older draft','Inbox','Choose Use draft, add a personal note, then choose When checks pass and Watch checks. Open Review reply. After the result changes, compare the new wording with your original.','inbox','desk'],
 ['plug','Start with a working shell','First launch','Type pwd. Choose Connect Inbox and Calendar, switch off Calendar and choose Connect selected tools. Open Maya’s launch review email to add a calendar agent when you need it.','setup','desk'],
 ['sun','Answer once, on either screen','Today','Respond to the welcome screen question on the phone. Watch both counts change and open the task on the desktop.','phone','both'],
 ['plug','Connect your Work tools','First launch','Open Connection settings and choose Claude Code on Remote PC. Leave Email, Slack, Jira and Calendar checked. Apply the plan, filter the inbox to Slack and check where a reply will go.','setup','desk'],
 ['mail','Use a test result in a reply','Inbox','Open Maya’s Friday email. Choose When checks pass and Watch checks. Review the result from Remote PC before using the draft.','inbox','desk'],
 ['both','See what depends on Remote PC','Devices','Open Manage for Remote PC. Simulate going offline and check which calendars, tasks and terminals are still available.','devices','desk'],
 ['plug','Fix a missing calendar tool','Missing MCP tool','From Maya’s message, choose Check calendar. Follow the simulated setup in Claude Code and recheck its tools. Codex keeps the inbox available.','missing','desk'],
 ['calendar2','Turn a message into a meeting','Daily workspace','Open Storefront launch review. Check the two proposed times, then choose More times. See why 3 PM is unavailable. Review the guests before sending a sample invite.','inbox','desk'],
 ['both','Start here, finish on the phone','Both devices','Open Storefront launch review and make a task on desktop. Open Tasks on the phone. A change on either screen updates the same task on the other.','inbox','both'],
 ['terminal','Link a terminal to a task','Terminal','Start a shell in storefront. Run pwd, choose Link task and select a master profile. Return to the original shell and check its history.','agents','desk'],
 ['terminal','Keep a developer in flow','Terminal','Split right and run git status. Open the same group on the phone. Type on either device and verify that each unsent draft stays on its own screen.','agents','both'],
 ['offline','Lose a connection safely','Remote PC offline','Open Release notes. The last screen is visible, but typing is blocked. Choose Devices and reconnect Remote PC.','offline','desk'],
 ['geniSpark','Continue the same conversation','Both devices','Ask Geni on the desktop for your agenda. Choose My computer in Ask Geni on the phone and continue there. Switch to Remote PC and check that the conversation is separate.','today','both'],
 ['clock','Finish with a follow-up','Meetings','On desktop open Ask Geni, select Live meeting and start a sample call. Take a private note and ask about the next step. Finish and open the recap from Calendar on the phone.','meetings','both']
]
const findings=[
 ['Use the tools of an existing agent','MCP lets a client discover the tools offered by a server and call a selected tool. Its specification recommends keeping the user in control.','Geni finds which agent on which computer can handle each request. It checks the target account and required action separately. A mailbox agent with read access cannot send. Only an approved agent contacts its MCP server.',[['MCP · Tools','https://modelcontextprotocol.io/specification/2025-06-18/server/tools']]],
 ['One list, explicit accounts','Outlook supports a consolidated inbox alongside account views.','Togle starts with All accounts. Show the account and destination on each review. Replies inherit the original mailbox, Slack thread or Jira issue.',[['Outlook · Unified inbox','https://support.microsoft.com/en-gb/outlook/how-do-i-consolidate-unify-my-email-accounts-in-my-inbox?nochrome=&shownav=false'],['Outlook · Calendars','https://support.microsoft.com/en-au/outlook/training/merge-or-combine-calendars-in-outlook-mobile']]],
 ['Ask only when the work needs it','Google recommends requesting authorization in context and handling partial grants.','Geni preserves the request while the user selects agents. If a tool is missing, the user fixes it in that profile. Togle never asks for a mailbox password.',[['Google · Authorization practices','https://developers.google.com/identity/protocols/oauth2/resources/best-practices']]],
 ['Offer times inside the conversation','Gmail can propose time slots from a message. Google Calendar checks availability on selected calendars.','Extract the request, duration and guests. Offer two times, reveal conflicts on demand and use “Busy” for a personal appointment in a work flow. Confirm the final guest list.',[['Gmail · Suggested times','https://support.google.com/mail/answer/16865189?hl=en'],['Calendar · Availability','https://support.google.com/calendar/answer/10730791?hl=en']]],
 ['Keep triage separate from execution','Linear separates snoozing a notification from actions on the underlying issue.','Handled clears a conversation from Priority. It never completes the task or closes the terminal. Repeated task creation returns to the existing link.',[['Linear · Inbox','https://linear.app/docs/inbox']]],
 ['Let the terminal stand on its own','Warp offers independent panes and a command palette. VS Code distinguishes reconnecting a session from starting a new process.','Link a running group to a task and keep its shells open. Each authorized device can send input and holds its own draft.',[['Warp · Panes','https://docs.warp.dev/terminal/windows/split-panes/'],['Warp · Command palette','https://docs.warp.dev/terminal/command-palette/'],['VS Code · Sessions','https://code.visualstudio.com/docs/terminal/advanced']]],
 ['Make meeting prep traceable','Outlook uses editable draft agendas for AI-assisted meeting creation.','A brief links to its invitation and relevant email. Handwritten notes stay on the device. A separate, reviewed action turns a recap into a task.',[['Microsoft · Meeting agendas','https://support.microsoft.com/en-gb/outlook/copilot-outlook/create-a-meeting-agenda-with-copilot-in-outlook?nochrome=true']]]
]
export function Guide({close,jump,openCases}){
 const [section,set]=useState('overview')
 const sections=[['overview','Overview'],['try','Try the flows'],['model','Product decisions'],['research','Evidence'],['test','Usability tests']]
 function visit(id){
  set(id)
  document.getElementById('design-'+id)?.scrollIntoView({block:'start'})
 }
 return <section className="guide-veil guide scroller grow"><div className="research-page">
 <aside>{sections.map(([key,name])=><button key={key} aria-current={key===section?'location':undefined} onClick={()=>visit(key)}>{name}</button>)}<Btn kind="text" icon="left" onClick={close}>Back to design</Btn></aside>
 <article><section id="design-overview" className="research">
 <div className="row"><Orb s={29}/><b>Togle Astra · Design research</b></div>
 <h1>What is Geni handling for you?</h1>
 <p>Tell Geni the outcome you want. Check the proposed scope and change the agents only if you need to. Today keeps the next decision near the evidence, whether it came from a terminal, a meeting or a message.</p>
 {[
 ['Let one session coordinate others','Choose a CLI, link agents on different computers and review their instructions. Keep each inbox reply and meeting brief with its source.','Open Friday release','coordinate'],
 ['Follow a goal across agents','A failed export check needs a change, an independent review and another staging run. Inspect each step before approving the reply to Maya.','Try the failed check','failed'],
 ['Start with the terminal','A list of setup fields delays the first command. Show a working shell and a plan you can edit or skip.','Try first launch','setup'],
 ['Answer once','The same question can surface in a task, a terminal and on your phone. Give it one place in Today.','Compare both screens','phone'],
 ['Connect the reply to the work','When a customer asks about Friday, use the release checks from Remote PC to prepare a reply. Wait for approval before sending.','Try the inbox','inbox'],
 ['Keep the account and computer separate','Work mail follows the person. A specific profile on a specific computer handles each requested action through MCP.','Inspect devices','devices']
 ].map(([title,description,label,id])=><section key={id}><h3>{title}</h3><p>{description}</p><Btn kind="text" onClick={()=>jump(id,id==='phone'?'both':'desk')}>{label}<I n="arrowNE" s={14}/></Btn></section>)}
 </section>
 <div id="design-try"><h2>Try the flows</h2><p>Each example starts with fresh sample data. No mail, meetings or shell commands leave this page.</p>
 <div className="trials">{trials.map(([icon,title,label,body,page,mode])=><button key={title} onClick={()=>jump(page,mode)}><div className="row"><I n={icon} s={19}/><b>{label}</b><span className="grow"/><I n="arrowNE" s={15}/></div><h3>{title}</h3><p>{body}</p></button>)}</div></div>
 <div id="design-model" className="research">
 <h2>Business rules and decisions</h2>
 <p>Explore the decisions behind each workflow. Try the normal path, a blocked action or a recovery in a separate sample workspace.</p>
 <div className="row wrap"><Btn kind="soft" icon="tasks" onClick={()=>openCases()}>Browse cases</Btn>
 <Btn kind="outline" icon="book" onClick={()=>openCases('rules')}>Decision index</Btn></div>
 <h2>What belongs where</h2>
 <p>Ask Geni coordinates the agents on your computers. They read messages, check calendars and carry out approved changes with their own MCP tools. Togle brings results together on desktop and phone. Tasks and terminals keep their specific host.</p>
 {[
 ['Today · What needs me','Ask Geni a question or give agents a goal. While Geni watches a release, the request moves below urgent questions and leaves the count on both devices. It returns when the reply needs approval or the check needs help.'],
 ['Geni · When to interrupt','Geni shows questions, problems and approvals in Decisions. Check Activity for routine reports and optional preparation. If several conversations or meetings match, Geni asks you to choose.'],
 ['Goals · Who does what','Geni suggests two roles on one project. Customize plan lets you change either role. Review starts after implementation. A linked release also needs staging evidence from the selected computer. You can pause a plan, inspect each session or stop the next step. Sending the final email is a separate decision.'],
 ['Devices · Where work lives','Start with one computer. Rename it or add another computer. If you pair a phone, choose what it can see and control on each computer.'],
 ['Tasks · All','Your open and completed work lives here. Create a to-do or link an agent. Ask Geni to “Work through my to-dos” to handle eligible Work tasks one at a time. Phone-only tasks stay private.'],
 ['Tasks · Suggested','Geni explains each follow-up using its original message or meeting. Add to Tasks creates one to-do in All. Dismiss hides the idea with an option to undo. Neither action sends a message or starts an agent.'],
 ['Tasks · Scheduled','Give Geni a time, such as “Review builds every weekday at 9 AM”. Check the next run, pause it or review the history here. Add follow-up turns a ready report into a task in All. Background checks stay with their schedules.'],
 ['Sessions · Where code runs','New session offers Terminal, Agent and Geni. Geni requires at least one child. Create a child or reuse an existing agent, including on another computer in the same account. Each opens in its own terminal. Make Geni keeps the original tabs and task. Open Geni on a task lets you consult the coordinator beside the task.'],
 ['Inbox · What needs a response','One Inbox coordinator combines email, Slack and Jira using one internal agent per account. Narrow a question by account or service. Read messages or type manually without starting an agent. Ask about a thread to open its own conversation. Review the recipient, channel or issue before posting.'],
 ['Calendar · When we meet','A separate Calendar coordinator combines results from each authorized account. Browse events without switching conversations. Prepare one event on demand and go back to your Calendar question. Private commitments can block a time without disclosing their titles to another account.'],
 ['Direct account access · Who answers','Manage Inbox and Manage Calendar open Geni for the whole area. Open All accounts to talk to one account directly or review its checks and connections. Filtering the list keeps the coordinator in charge. Account agents stay out of the project list.'],
 ['Ask Geni · How to get it done','Use the chosen CLI profile for everyday chat. Each named coordinator, conversation and event has its own context. A paired phone asks the selected computer. Live meeting runs on desktop and keeps private questions and notes separate. A finished recap can become a task.'],
 ['Settings · One place for each control','Search by name or feature. Shortcuts from the terminal, Geni, Inbox, Calendar and Devices open the matching section.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}
 <section><h3>One agent for an account</h3><p>Ask “Use one agent for my Work tools.” Check the account and select the tools you want. Open Connection settings to change the suggested computer or profile. Geni checks each tool before connecting. You can keep mail, Slack, Jira and Calendar together or change one tool in Settings. Personal uses its own profile.</p><p>A message stays tied to its original mailbox, thread or issue. You review the exact destination and agent for each action. If the agent goes offline, its tools pause. Reassigning a tool invalidates pending approvals for that tool. Coding sessions and their master agents stay independent.</p></section>
 <h3>What still needs native work</h3><p>The preview uses a fixed sample clock, deterministic responses and shared in-memory state. The native client will need to discover actual agent tools, verify profile and service identities, scope each action, deduplicate results across devices and recover from interrupted requests. A real shell, microphone and live mail are out of scope here.</p></div>
 <div id="design-research" className="research"><h2>What informed the design</h2><p>Desk research using published product documentation and the existing Togle prototype. The following choices are hypotheses for Togle. They still need testing with users. Source links open in a browser.</p>
 {findings.map(([h,evidence,choice,links],index)=><section key={h}><h3>{h}</h3><p>{evidence}</p><p>{choice}</p><Btn kind="text" onClick={()=>jump(['setup','inbox','missing','meetings','inbox','agents','meetings'][index],'desk')}>See in design<I n="arrowNE" s={14}/></Btn><div className="row wrap">{links.map(([name,url])=><a key={url} target="_blank" rel="noreferrer noopener" href={url}>{name}<I n="arrowNE" s={13}/></a>)}</div></section>)}</div>
 <div id="design-test" className="research"><h2>How we’ll know it helps</h2><p>Proposed usability study. Observe five people who manage multiple accounts and five developers who use remote terminals. Alternate which prototype they try first. No results have been collected.</p>
 {[
 ['Delegate a release','Can people tell which agent is changing the code, who will review it and what still needs approval? Disconnect Remote PC and record whether they know how to resume.'],
 ['Verify an edited draft','Change the test result during review. Ask people to preserve their note and update only the result. Count any attempts to approve obsolete wording.'],
 ['Connect a work inbox','Start with no assigned agents. Can people connect three tools, skip Calendar and find the computer in Connection settings? Aim for 8 of 10 without coaching.'],
 ['Schedule without leaking private details','From Maya’s request, find a conflict-free slot and identify the sender and guests. Target a 30% lower median time than the original, with zero wrong-account sends.'],
 ['Follow up on another device','Create one task from an email. Locate it on the phone, mark it done and return to the source. Count duplicate tasks, wrong-device actions and backtracks.'],
 ['Resume a terminal','Ask each developer to reach a group, link it to a task and recover its shell history. Check that authorized devices can type, denied devices cannot, and no duplicate sessions appear.'],
 ['Recover after a lost grant','Remove the Work calendar MCP tool. Can people identify the affected agent, repair only its connection and continue scheduling? Record help requests, abandonment and a 1–7 ease rating.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}</div>
 <Btn kind="soft" icon="left" onClick={close}>Back to design</Btn></article></div></section>
}
