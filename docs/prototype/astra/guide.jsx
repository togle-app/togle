import React,{useState} from 'react'
import {Btn,I,Orb} from './ui'
const trials=[
 ['plug','Start with a working shell','First launch','Type pwd. In Geni’s plan, switch off Calendar and apply the plan. Open Maya’s launch review email to add a calendar agent when you need it.','setup','desk'],
 ['sun','Answer once, on either screen','Today','Respond to the welcome screen question on the phone. Watch both counts change and open the task on the desktop.','phone','both'],
 ['plug','Give one agent the Work account','First launch','Choose Claude Code on TSOL. Leave Email, Slack, Jira and Calendar checked. Apply the plan, filter the inbox to Slack and check where a reply will go.','setup','desk'],
 ['mail','Use a test result in a reply','Inbox','Open Maya’s Friday email. Choose When checks pass and Watch checks. Review the result from TSOL before using the draft.','inbox','desk'],
 ['both','See what depends on TSOL','Devices','Open Manage for TSOL. Simulate going offline and check which calendars, tasks and terminals are still available.','devices','desk'],
 ['plug','Fix a missing calendar tool','Missing MCP tool','From Maya’s message, choose Check calendar agent. Follow the simulated setup in Claude Code and recheck its tools. Codex keeps the inbox available.','missing','desk'],
 ['calendar2','Turn a message into a meeting','Daily workspace','Open Storefront launch review. Check the two proposed times, then choose More times. See why 3 PM is unavailable. Review the guests before sending a sample invite.','inbox','desk'],
 ['both','Start here, finish on the phone','Both devices','Open Storefront launch review and make a task on desktop. Open Tasks on the phone. A change on either screen updates the same task on the other.','inbox','both'],
 ['terminal','Switch session type','Terminal','Use the shell shortcut on a pinned folder. Run pwd and open Terminal group to add a master agent. Switch back. Check the command history in the original shell.','agents','desk'],
 ['terminal','Keep a developer in flow','Terminal','Try git status and cargo test, split right and switch to the new shell. On the phone, open Storefront and take control. The desktop switches to view only.','agents','both'],
 ['offline','Lose a connection safely','TSOL offline','Open Release notes. The last screen is visible, but typing is blocked. Choose Devices and reconnect TSOL.','offline','desk'],
 ['clock','Finish with a follow-up','Meetings','Open a meeting, choose Sources to add a related task and start sample notes. Finish the meeting, then accept its follow-up once from either device.','meetings','both']
]
const findings=[
 ['Use the tools of an existing agent','MCP lets a client discover the tools offered by a server and call a selected tool. Its specification recommends keeping the user in control.','Geni finds which agent on which computer can handle each request. It checks the target account and required action separately. A mailbox agent with read access cannot send. Only an approved agent contacts its MCP server.',[['MCP · Tools','https://modelcontextprotocol.io/specification/2025-06-18/server/tools']]],
 ['One list, explicit accounts','Outlook supports a consolidated inbox alongside account views.','Togle starts with All accounts. Show the account and destination on each review. Replies inherit the original mailbox, Slack thread or Jira issue.',[['Outlook · Unified inbox','https://support.microsoft.com/en-gb/outlook/how-do-i-consolidate-unify-my-email-accounts-in-my-inbox?nochrome=&shownav=false'],['Outlook · Calendars','https://support.microsoft.com/en-au/outlook/training/merge-or-combine-calendars-in-outlook-mobile']]],
 ['Ask only when the work needs it','Google recommends requesting authorization in context and handling partial grants.','Geni preserves the request while the user selects agents. If a tool is missing, the user fixes it in that profile. Togle never asks for a mailbox password.',[['Google · Authorization practices','https://developers.google.com/identity/protocols/oauth2/resources/best-practices']]],
 ['Offer times inside the conversation','Gmail can propose time slots from a message. Google Calendar checks availability on selected calendars.','Extract the request, duration and guests. Offer two times, reveal conflicts on demand and use “Busy” for a personal appointment in a work flow. Confirm the final guest list.',[['Gmail · Suggested times','https://support.google.com/mail/answer/16865189?hl=en'],['Calendar · Availability','https://support.google.com/calendar/answer/10730791?hl=en']]],
 ['Keep triage separate from execution','Linear separates snoozing a notification from actions on the underlying issue.','Handled clears a conversation from Priority. It never completes the task or closes the terminal. Repeated task creation returns to the existing link.',[['Linear · Inbox','https://linear.app/docs/inbox']]],
 ['Let the terminal stand on its own','Warp offers independent panes and a command palette. VS Code distinguishes reconnecting a session from starting a new process.','A terminal group can grow into a session with a master agent and shell tabs. Keep each terminal alive through the switch. Only one device has input control at a time.',[['Warp · Panes','https://docs.warp.dev/terminal/windows/split-panes/'],['Warp · Command palette','https://docs.warp.dev/terminal/command-palette/'],['VS Code · Sessions','https://code.visualstudio.com/docs/terminal/advanced']]],
 ['Make meeting prep traceable','Outlook uses editable draft agendas for AI-assisted meeting creation.','A brief links to its invitation and relevant email. Handwritten notes stay on the device. A separate, reviewed action turns a recap into a task.',[['Microsoft · Meeting agendas','https://support.microsoft.com/en-gb/outlook/copilot-outlook/create-a-meeting-agenda-with-copilot-in-outlook?nochrome=true']]]
]
export function Guide({close,jump}){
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
 <h1>Which decisions still need you?</h1>
 <p>Opening a terminal should be immediate. If you want help with your day, Geni can find an agent that already has the right tools. One list then shows what needs an answer, wherever the work is running.</p>
 {[
 ['Start with the terminal','A list of setup fields delays the first command. Show a working shell and a plan you can edit or skip.','Try first launch','setup'],
 ['Answer once','The same question can surface in a task, a terminal and on your phone. Give it one place in Today.','Compare both screens','phone'],
 ['Connect the reply to the work','When a customer asks about Friday, use the release checks from TSOL to prepare a reply. Wait for approval before sending.','Try the inbox','inbox'],
 ['Keep the account and computer separate','Work mail follows the person. A specific profile on a specific computer handles each requested action through MCP.','Inspect devices','devices']
 ].map(([title,description,label,id])=><section key={id}><h3>{title}</h3><p>{description}</p><Btn kind="text" onClick={()=>jump(id,id==='phone'?'both':'desk')}>{label}<I n="arrowNE" s={14}/></Btn></section>)}
 </section>
 <div id="design-try"><h2>Try the flows</h2><p>Each example starts with fresh sample data. No mail, meetings or shell commands leave this page.</p>
 <div className="trials">{trials.map(([icon,title,label,body,page,mode])=><button key={title} onClick={()=>jump(page,mode)}><div className="row"><I n={icon} s={19}/><b>{label}</b><span className="grow"/><I n="arrowNE" s={15}/></div><h3>{title}</h3><p>{body}</p></button>)}</div></div>
 <div id="design-model" className="research">
 <h2>What belongs where</h2>
 <p>Ask Geni coordinates the agents on your computers. They read messages, check calendars and carry out approved changes with their own MCP tools. Togle brings results together on desktop and phone. Tasks and terminals keep their specific host.</p>
 {[
 ['Today · What needs me','On phones, keep Today, Tasks, Inbox and Calendar in the bottom bar. Ask Geni opens from the header. Show blocked agents first. A read email stays here until it is handled, snoozed or answered. The count changes on both screens.'],
 ['Devices · Where work lives','Show what goes offline with each computer. A remote view preserves the original session and its current input owner.'],
 ['Tasks · What I owe','A personal task needs a title and a home device. An agent is optional. Link one later without losing the original message. A working update disappears when the final reply arrives.'],
 ['Sessions · Where code runs','Expand a device, project and session to reach a terminal. Launch directly from pinned folders. A master agent opens first and stays alongside shell tabs. Switch back to a terminal group and the agent stays open as an ordinary tab. On a phone, use the terminal icon in Today or Tasks.'],
 ['Inbox · What needs a response','Bring email, Slack and Jira into one queue. Filter by account or source. Review the recipient, channel or issue before posting. Keep handled, snoozed and linked task states distinct.'],
 ['Calendar · When we meet','Remember Agenda or Week separately on desktop and phone. Open event details inside the selected view. Use private commitments only to block conflicting times across accounts.'],
 ['Ask Geni · How to get it done','The same action is available directly and through chat. Suggest a next step from the current item, ask about unresolved choices, then present an editable review. Make repeated checks opt-in.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}
 <section><h3>One agent for an account</h3><p>Ask “Use one agent for my Work tools.” Pick Codex on Studio PC or Claude Code on TSOL. Geni checks each MCP tool on the selected profile. You can keep mail, Slack, Jira and Calendar together or change one tool in Settings. Personal uses its own profile.</p><p>A message stays tied to its original mailbox, thread or issue. You review the exact destination and agent for each action. If the agent goes offline, its tools pause. Reassigning a tool invalidates pending approvals for that tool. Coding sessions and their master agents stay independent.</p></section>
 <h3>What still needs native work</h3><p>The preview uses a fixed sample clock, deterministic responses and shared in-memory state. The native client will need to discover actual agent tools, verify profile and service identities, scope each action, deduplicate results across devices and recover from interrupted requests. A real shell, microphone and live mail are out of scope here.</p></div>
 <div id="design-research" className="research"><h2>What informed the design</h2><p>Desk research using published product documentation and the existing Togle prototype. The following choices are hypotheses for Togle. They still need testing with users. Source links open in a browser.</p>
 {findings.map(([h,evidence,choice,links],index)=><section key={h}><h3>{h}</h3><p>{evidence}</p><p>{choice}</p><Btn kind="text" onClick={()=>jump(['setup','inbox','missing','meetings','inbox','agents','meetings'][index],'desk')}>See in design<I n="arrowNE" s={14}/></Btn><div className="row wrap">{links.map(([name,url])=><a key={url} target="_blank" rel="noreferrer noopener" href={url}>{name}<I n="arrowNE" s={13}/></a>)}</div></section>)}</div>
 <div id="design-test" className="research"><h2>How we’ll know it helps</h2><p>Proposed usability study. Observe five people who manage multiple accounts and five developers who use remote terminals. Alternate which prototype they try first. No results have been collected.</p>
 {[
 ['Connect a work inbox','Start with no assigned agents. Can people choose one agent for three tools, skip the calendar and identify the device? Aim for 8 of 10 without coaching.'],
 ['Schedule without leaking private details','From Maya’s request, find a conflict-free slot and identify the sender and guests. Target a 30% lower median time than the original, with zero wrong-account sends.'],
 ['Follow up on another device','Create one task from an email. Locate it on the phone, mark it done and return to the source. Count duplicate tasks, wrong-device actions and backtracks.'],
 ['Resume a terminal','Ask each developer to reach a session, switch its type, recover its shell history and hand off input. All five should name the host and input owner before typing. No duplicate sessions or replayed input.'],
 ['Recover after a lost grant','Remove the Work calendar MCP tool. Can people identify the affected agent, repair only its connection and continue scheduling? Record help requests, abandonment and a 1–7 ease rating.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}</div>
 <Btn kind="soft" icon="left" onClick={close}>Back to design</Btn></article></div></section>
}
