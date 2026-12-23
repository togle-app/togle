import React,{useState} from 'react'
import {Modal,Btn,Seg,I,Orb} from './ui'
const trials=[
 ['plug','Set up without visiting Settings','First setup','Choose Work, keep only Read email, then ask Geni for a meeting time from Maya’s message. The calendar request appears when you need it.','setup','desk'],
 ['calendar2','Turn a message into a meeting','Daily workspace','Open Maya’s email. Check the two proposed times, then choose More times. See why 3 PM is unavailable. Review the guests before sending a sample invite.','inbox','desk'],
 ['both','Start here, finish on the phone','Both devices','Make a task from Maya’s email on desktop. Open Tasks on the phone. A change on either screen updates the same task on the other.','inbox','both'],
 ['terminal','Keep a developer in flow','Terminal','Try git status and cargo test, split right and switch to the new shell. On the phone, open Storefront and take control. The desktop switches to view only.','agents','both'],
 ['offline','Lose a connection safely','TSOL offline','Open Release notes. The last screen is visible, but typing is blocked. Choose Devices and reconnect TSOL.','offline','desk'],
 ['clock','Finish with a follow-up','Meetings','Open a meeting, choose Sources to add a related task and start sample notes. Finish the meeting, then accept its follow-up once from either device.','meetings','both']
]
const findings=[
 ['One list, explicit accounts','Outlook supports a consolidated inbox alongside account views.','Togle starts with All accounts. Keep a label on each result and the full address on every review. Replies inherit the source mailbox.',[['Outlook · Unified inbox','https://support.microsoft.com/en-gb/outlook/how-do-i-consolidate-unify-my-email-accounts-in-my-inbox?nochrome=&shownav=false'],['Outlook · Calendars','https://support.microsoft.com/en-au/outlook/training/merge-or-combine-calendars-in-outlook-mobile']]],
 ['Ask only when the work needs it','Google recommends requesting authorization in context and handling partial grants.','Geni keeps the original request while the user grants or declines access. A mail connection works on its own. Sign-in to Codex gives no mailbox access.',[['Google · Authorization practices','https://developers.google.com/identity/protocols/oauth2/resources/best-practices']]],
 ['Offer times inside the conversation','Gmail can propose time slots from a message. Google Calendar checks availability on selected calendars.','Extract the request, duration and guests. Offer two times, reveal conflicts on demand and use “Busy” for a personal appointment in a work flow. Confirm the final guest list.',[['Gmail · Suggested times','https://support.google.com/mail/answer/16865189?hl=en'],['Calendar · Availability','https://support.google.com/calendar/answer/10730791?hl=en']]],
 ['Keep triage separate from execution','Linear separates snoozing a notification from actions on the underlying issue.','Handled clears a conversation from Priority. It never completes the task or closes the terminal. Repeated task creation returns to the existing link.',[['Linear · Inbox','https://linear.app/docs/inbox']]],
 ['Let the terminal stand on its own','Warp offers independent panes and a command palette. VS Code distinguishes reconnecting a session from starting a new process.','Keep the original agent in the first tab. Label every device, preserve panes and give only one device input at a time. Opening a shell is independent of creating a task.',[['Warp · Panes','https://docs.warp.dev/terminal/windows/split-panes/'],['Warp · Command palette','https://docs.warp.dev/terminal/command-palette/'],['VS Code · Sessions','https://code.visualstudio.com/docs/terminal/advanced']]],
 ['Make meeting prep traceable','Outlook uses editable draft agendas for AI-assisted meeting creation.','A brief links to its invitation and relevant email. Handwritten notes stay on the device. A separate, reviewed action turns a recap into a task.',[['Microsoft · Meeting agendas','https://support.microsoft.com/en-gb/outlook/copilot-outlook/create-a-meeting-agenda-with-copilot-in-outlook?nochrome=true']]]
]
export function Guide({close,jump,sectionStart}){
 const [section,set]=useState(sectionStart)
 return <div className="guide-veil"><Modal close={close} title="Astra design notes" wide className="guide">
 <Seg options={[['try','Try it'],['model','Product decisions'],['research','Research'],['test','Test plan']]} label="Design notes" value={section} set={set}/>
 {section==='try'&&<><div className="guideintro"><Orb s={41}/><div><h2>Your accounts travel. Your terminals stay put.</h2><p>Choose a flow to reset the sample workspace. Nothing here sends email, changes a calendar or runs commands on your computer.</p></div></div>
 <div className="trials">{trials.map(([icon,title,label,body,page,mode])=><button key={title} onClick={()=>jump(page,mode)}><div className="row"><I n={icon} s={19}/><b>{label}</b><span className="grow"/><I n="arrowNE" s={15}/></div><h3>{title}</h3><p>{body}</p></button>)}</div></>}
 {section==='model'&&<div className="research">
 <h2>One workspace, four destinations</h2>
 <p>Astra keeps Togle’s task conversation and agent terminal separate. It removes the need to set up an agent, a role and a schedule just to see an inbox. People who only want a shell can open one immediately.</p>
 {[
 ['Tasks · What I owe','A personal task needs a title and a home device. An agent is optional. Link one later without losing the original message. A working update disappears when the final reply arrives.'],
 ['Agents · Where code runs','Use the exact session on its host. Device access, current input owner and account limits are different things. Match verified account identities across devices before combining usage.'],
 ['Inbox · What needs a response','One queue across connected mailboxes. Filter by account and keep source identity attached through drafting and approval. Keep handled, snoozed and linked task states distinct.'],
 ['Meetings · When we meet','Put the calendar, availability, preparation and next steps together. Use private commitments only to block conflicting times across accounts.'],
 ['Ask Geni · How to get it done','The same action is available directly and through chat. Suggest a next step from the current item, ask about unresolved choices, then present an editable review. Make repeated checks opt-in.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}
 <section><h3>Where setup gets shorter</h3><p>The original prototype starts Geni with an AI connection check. Astra proposes that Togle can guide setup before a model is connected. A local flow handles account selection, consent and the first list of priorities. More advanced actions can ask for AI access when needed.</p><p>With the sample Work account, choose Work, continue with Microsoft, then allow access. The first result appears in place. A real provider may require extra sign-in steps. Choose just email to defer calendar setup, or open a shell immediately.</p></section>
 <h3>What still needs native work</h3><p>The preview uses a fixed sample clock, deterministic responses and shared in-memory state. Production needs verified provider sign-in, scoped grants for each operation, stable account and session IDs, offline recovery, and an idempotent handoff protocol. A real shell, microphone and live mail are out of scope here.</p></div>}
 {section==='research'&&<div className="research"><h2>What informed the design</h2><p>Desk research using published product documentation and the existing Togle prototype. The following choices are hypotheses for Togle. They still need testing with users. Source links open in a browser.</p>
 {findings.map(([h,evidence,choice,links])=><section key={h}><h3>{h}</h3><p>{evidence}</p><p>{choice}</p><div className="row wrap">{links.map(([name,url])=><a key={url} target="_blank" rel="noreferrer noopener" href={url}>{name}<I n="arrowNE" s={13}/></a>)}</div></section>)}</div>}
 {section==='test'&&<div className="research"><h2>How we’ll know it helps</h2><p>Proposed usability study. Observe five people who manage multiple accounts and five developers who use remote terminals. Alternate which prototype they try first. No results have been collected.</p>
 {[
 ['Connect a work inbox','Start with no connected accounts. Can people get the first useful result, decline calendar access and explain what was shared? Aim for 8 of 10 without coaching.'],
 ['Schedule without leaking private details','From Maya’s request, find a conflict-free slot and identify the sender and guests. Target a 30% lower median time than the original, with zero wrong-account sends.'],
 ['Follow up on another device','Create one task from an email. Locate it on the phone, mark it done and return to the source. Count duplicate tasks, wrong-device actions and backtracks.'],
 ['Resume a terminal','Ask each developer to reach the exact session, split a shell and hand off input. All five should name the host and input owner before typing. No duplicate sessions or replayed input.'],
 ['Recover after a lost grant','Expire the work calendar. Can people restore just that source while personal mail and ongoing sessions remain available? Record help requests, abandonment and a 1–7 ease rating.']
 ].map(([h,b])=><section key={h}><h3>{h}</h3><p>{b}</p></section>)}</div>}
 </Modal></div>
}
