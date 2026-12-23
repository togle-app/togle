# Ask Geni

Open **Ask Geni** in the desktop title bar or on a paired phone. The conversation is the entire Geni interface. Use plain language, or type `/` for available skills and shortcuts. Geni opens the relevant part of Tasks, Agents, Inbox, Meetings or Settings as you work.

When an agent needs you, **Ask Geni** lists the account, session and device above the message box. Choose **Answer** for a question or **Review** for an approval to open the matching session. Reading the notice clears its unread count. The action stays available until the request is resolved.

## Choose where Geni runs

On your phone, open **Ask Geni**. Each computer or VPS becomes available as soon as it confirms access. The first time, if only one host allows Geni, Togle selects it after checking the group. Otherwise choose one. Check **Geni runs on** above the conversation. Every question, including a shortcut, uses that host’s AI model, account and preferences.

If the host is offline or the model cannot answer, your question stays in the composer. Togle won’t send it to another host. When switching computers, **Keep my draft** takes you back to the original host. **Discard draft and switch** removes the unsent question and opens the other host. Neither choice sends a message.

Asking Geni to open Inbox or Meetings on a phone opens the [group view](device-group.md) on the phone. Each source shares only what the phone is allowed to see. Geni on a VPS cannot use the phone to read another computer’s Inbox. Check the computer named on each review before you approve work. You can read shared briefs and request preparation on a phone. Live meeting tools stay on the desktop.

If the phone shows **Phone access is off**, open **Settings → Devices** on that computer, select the phone and choose **Review Geni access**. For a VPS in Native Dev, open **Share a VPS project** on the managing computer. Select the phone and choose **Ask Geni on this VPS**. Review the server connection and phone access separately. The [headless host commands](../native/README.md#device-enrollment) also support this setup.

To continue a saved conversation, also choose **Share Ask Geni history**. This lets the phone read, add to and clear that conversation. With only **Ask Geni** enabled, the host keeps short-term context for that phone separately. The phone sends the current question and a reference to the last reply. Earlier saved conversations stay private.

Geni can explain a requested change. Togle shows the actual review and result separately. Check the task, time and profile before confirming a schedule. A failed model request leaves the schedule unchanged. A change in account, device access or the reviewed schedule can invalidate a confirmation.

## Talk to Geni

Ask “Where do I connect my API account?”, “Show scheduled jobs” or “Open the Export session”. Geni can guide you by opening the right part of Togle on the device where you asked. If several sessions match, include the computer name.

With a tool-capable model, Geni can use `togle_ui` to inspect the current screen name and available destinations, open a control, prefill a new job, meeting, goal, skill or to-do, show a proposed change for review or go back. It sees named destinations through this tool. It receives no screen pixels, passwords or unfinished form contents. The app applies navigation with the answer. Switching views during a request, closing chat or reading history prevents an old answer from taking over.

Type `/models`. Pick from the models offered by this desktop connection or choose **Automatic** to follow the connection default. The choice applies to chat and planning for this assistant account in this workspace. Owners and authorized phones see the same choice. Other agents and the configured routes for quick replies, screenshots and AI suggestions keep their settings.

## Know who's working

Geni is your personal assistant. It tracks shared agents, explains what needs a decision, and helps prepare and follow meetings. Workers keep their own sign-ins and sessions. In **Settings → Assistant settings**, edit **Assistant name** and save it. The name belongs to this workspace and manager account. It follows that assistant to the phone. A reviewed message or delegation tells the worker who sent it on your behalf.

Type `/activity` to ask the desktop model about current work. The desktop counts each live agent session once. Extra terminal tabs, sign-ins and stopped sessions are excluded. A paired phone sees counts only for the shared project. Schedule totals require Tasks access.

| What you see | What it means |
| --- | --- |
| Geni is answering | The desktop has submitted your question to its configured AI model. |
| AI checks changes when needed | You enabled AI suggestions. The desktop can request a check when relevant work changes and usage permits. |
| Reading agent updates | The assistant is reading existing evidence. The workers stay undisturbed. |
| Comparing agent progress | The assistant is using your selected AI to interpret those results. |
| Planning next steps | Geni is comparing the selected sessions against your goal and can draft messages for your review. |
| Scheduled tasks | The desktop has supplied a review or the result of your action. |
| Geni is paused | Monitoring and scheduled calls are on hold. You can still read saved chats. |

Try “Who are you?”, “What are you doing right now?” or “Which model are you using?” Each question goes to the selected desktop model. The header identifies the active connection. Each new reply keeps its own model label. Private meeting activity stays on the desktop.

## Try it with two agents

1. Connect an AI plan or API model in Settings. Each agent continues using its own sign-in and permissions. A text-only model can answer questions. Choose a model with action support to propose changes.
2. Say “Show agent updates” for a report grouped by decision, problem and status. It follows changed sessions while open, preserves your draft and leaves chat history alone. Choose **View all sessions** to browse beyond the first 24. Use `/updates Claude` for a filtered reply in chat. The desktop model answers the request. Browsing the resulting list keeps the original agent chats unread and sends no input to workers. Search can combine words from a project, computer, agent, title or status. A finished turn by itself doesn't tell you whether a task succeeded.
3. Ask “Get updates from Codex and tell me what to do next.” Geni can compare recent evidence from up to eight sessions with the last matching saved update, when one exists. It sends that context and your request to the selected model. Ask for a follow-up in the same message to review a proposed action. Open a source to see the original conversation in Agents. Compare suspected duplicates and keep both or review a stop. The same question from several sessions can be answered once for the recipients you choose. Permission requests stay separate.
4. Ask “Tell the tests agent to prioritize the login regression.” Review the recipient, computer and proposed text. Sending adds the message to the original session. It may be queued if the agent is busy. **Activity** links back to the session. A changed request, session or destination can require a fresh review.

Geni can read context and propose actions. Changes require your review or an approved schedule. Some actions open an existing Togle or Studio control to finish, including native permission prompts, sign-in and terminal interaction. A Geni grant of YOLO expires when the turn ends or after ten minutes. An existing manual grant remains yours to manage.

Type `/pause` to pause Geni for this desktop and phones using this workspace. It stops Geni's suggestions and screen monitoring, ends its timed grants and skips scheduled work due during the pause. Agents, ordinary controls, meeting notes and any recording continue. Switch between **General history** and **Meeting history** to read saved chats, including earlier preparation chats. You can copy text while paused. Live and post-call questions remain private to the desktop and stay out of this history. Resume to see recent changes. Choose a display again to resume monitoring. Closing the panel or switching phone tabs leaves the desktop running.

## Background checks in Native Dev

Ask “Set up my Inbox and Meetings” for both. Switch between **Email** and **Calendar** to review them separately. Each service requires a separate confirmation. A host grants setup of Email, Slack and Jira together. GitHub and Calendar each have a separate setup permission. You can also ask for one service, for example “Set up a calendar agent”, or use `/email-agent`, `/slack-agent`, `/jira-agent`, `/github-agent` or `/calendar`. Geni opens a review after asking the selected model. The two device labels answer different questions.

- **Geni runs on Work PC** tells you where the conversation and AI connection live.
- **Run on TSOL** tells you which host will use its own profile for the background check.

An existing connection takes priority. When you start a new check, Togle recommends an eligible VPS. You can name a host when asking “Set up email on Work PC” or “Check email on TSOL every weekday”. Only the requested host receives the request for setup options. If the host is missing, choose **Show all devices** to pick another one. Pick a profile that already has access to the service. Choose **Check once** to try it. Choose **Check now and schedule** to turn on recurring checks after the first successful account check. Reopen setup to pause or resume a check. The [Native Dev guide](../native/README.md#background-checks-in-ask-geni) lists current permissions, cadence and profile requirements.

Use **Check status** in Inbox or Meetings to see when a worker last published an update and whether it is still checking. If a check fails, look at the time of the last update before acting on the list. **Manage Email with Geni** opens a draft for the displayed host. Review it before sending. Use the equivalent action for GitHub, Slack, Jira or Calendar.

For an ordinary scheduled task, ask “Review builds every weekday at 9 AM on TSOL”. The time is local to TSOL. If you leave the host out, Togle can recommend an eligible VPS. Review the project, worker, date and time before saving. A request for a specific computer stays unassigned if that computer cannot take the work.

Revoking access pauses the checks that device set up. Restoring access leaves them off. Ask the original device to set up the service again, review the profile and choose **Verify again and schedule**. The host checks the original service account before resuming the same job.

For a VPS, ask “Help me set up Togle on my VPS” or use `/setup-vps` on the managing computer. In Togle Dev, a [private form](development.md#pair-devices) asks for the SSH name of your server. Choose **Connect**. Togle installs its host over SSH, shows the progress and continues with the sign-in. The connection stays open while the window is open. In an installed release, the page shows the [install command](reach.md#linux-without-a-desktop) for the server. A phone asks you to continue on the managing computer. Keep invitations, passwords, recovery keys and sign-in codes out of chat.

After pairing, select your phone or the managing computer under **Share a VPS project**. You can read messages and meeting briefs without permission to schedule agents. To set up background checks from the phone, enable the corresponding controls, review the changes and apply them on the named VPS. Ask Geni to set up the service separately. The phone still uses Geni on the computer you selected.

To ask Geni on the VPS itself, select the paired phone, then **Ask Geni on this VPS**. If the VPS has no AI connection, the form can offer an existing Codex sign-in. Review the profile and connect it. Phone access stays off until you choose **Allow Ask Geni on this phone** and confirm on the named VPS. You can now choose the VPS in Ask Geni on the phone. **Share saved Geni history** is optional. You can stop sharing history and keep asking questions.

## Set up my team

The following team skills describe the Electron reference experience. Native Dev currently uses the reviewed checks above for connected profiles.

Say “Help me set up my team” or ask for a specific role. The six built-in skills ship as [SKILL.md files](../src/main/geni/skills). Geni can read the matching instructions on demand and guide you one step at a time.

| Skill | What it helps you do |
| --- | --- |
| `/team` | Set up one or several roles and see the assigned profiles. |
| `/connect-profile` | Create an isolated Claude Code or Codex sign-in, or choose an existing separate CLI configuration folder. |
| `/email-agent` | Review important mail and draft replies privately. Use an existing mail connection or connect [Gmail](https://developers.google.com/workspace/gmail/api/guides/configure-mcp-server). |
| `/jira-agent` | Find blocked issues, due dates and next steps in [Jira](https://support.atlassian.com/atlassian-ai-gateway/docs/get-started-with-the-atlassian-remote-mcp-server/). |
| `/slack-agent` | Review unresolved [Slack](https://docs.slack.dev/ai/slack-mcp-server/connect-to-harnesses/) mentions and draft responses. |
| `/github-agent` | Prioritize [GitHub](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/customize-copilot/extend-copilot-with-tools-and-context/set-up-the-github-mcp-server) review requests and failed checks. |

1. Say “Help me set up a Jira agent.” Reply with a profile name or number. Say “new Claude” or “new Codex” for an isolated sign-in. If you use a named workspace, include the new profile under **Edit agents**.
2. Follow the instructions in chat and reply “done” when connected. To automate the remaining setup for that profile, reply “auto”. You can also start with “Automatically set up Jira and Slack agents on my work Codex profile using API + MCP.”
3. Geni can prepare a local work folder and register supported MCP connectors on an isolated local Claude Code or Codex profile. Other chat-capable CLIs use existing connections. Complete provider sign-in and consent when requested. Subscription or API billing describes the selected CLI’s current setup. Switching credentials happens in the CLI. Keep API keys and passwords out of chat.
4. Say “Check my Jira” to verify access. Geni asks the selected agent for private summaries and drafts. Permissions depend on your CLI and provider. A saved assignment still needs a successful check.
5. After a successful subscription check, say “Schedule Jira every weekday at 8:30 am.” Confirm the profile and host time in chat. The desktop must have a current allowance above the reserve. A paid API check requires confirmation for each run.

In the original app, an authorized phone can ask for an existing check and read the report in chat. Set up profiles and schedule service checks on the desktop. Say “Remove Jira agent” to remove an assignment. Replacing or removing an assignment cancels its schedule and leaves the CLI profile, its sessions and provider access intact.

## Scheduled jobs in Tasks

Open **Tasks → Scheduled** or ask “Show my scheduled jobs”. Choose **Schedule a task** to pick a worker, instructions and a one-time or weekday run. You can also type `/schedule-agent Review project milestones`. Edit ordinary jobs, see their next run, pause or resume them and confirm removals. Change a service review’s weekday time on desktop in Tasks or ask Geni in chat. Open a row for its history and reports. The host desktop must be awake and running Togle.

## Work through Tasks

Togle’s task scheduler checks the desktop list at the interval you select. Questions you send to Geni about the list use the desktop model. To change the interval, say “Check my to-dos daily” or type `/checks` to open **To-do checks**. Choose **Hourly**, **Daily** or **Off** and save. Daily checks use the desktop’s local time. A live meeting defers checks. Pause suspends them.

1. Say “Work through my to-dos”. Choose up to 12 existing items in the order you want them started. Items containing a command shortcut or an inbox request require separate handling.
2. Review the agent, desktop, working folder and remaining allowance. If needed, choose a local project folder on the desktop. The first selected task can start right away. A queue requires a confirmed sign-in and a current subscription allowance above your reserve. Starting a task can use that agent’s plan.
3. Choose **Start task** or **Start first and queue…**. Geni links the session to its original item. Each subsequent check can start one more approved item once the previous agent has replied and is idle. It waits for available usage. Changed items, a changed account or project, failed work and uncertain delivery require review. Unselected items and later additions stay out.
4. Open the linked session, check the result and review completion before checking the item off. To cancel pending work, open **To-do checks** and clear the queue. Started sessions stay in Agents. On Android these checks use the selected desktop’s list. Personal tasks on the phone remain separate.

## Coordinate several agents

1. Type `/goal Ship the pricing page by Friday`. You can also start with “My goal is …”. Geni suggests shared sessions by matching words in the title and project. Check the sessions and devices. You can select up to 12.
2. **Save goal** starts local monitoring. If you already enabled **AI suggestions**, the background model checks summaries of changes in the selected sessions. Other sessions can still raise local alerts. For an immediate plan choose **Save & plan**.
3. The goal shows the first blocker. Choose the session count for the linked list, or **Review blocker** to see the decision in context. **Plan next steps** reads recent evidence from those sessions using the desktop's chat model. It excludes previous conversation history. With a tool-capable model Geni can draft one handoff per eligible idle session, up to five proposals per reply. You review and send each one. Working agents continue without an interruption.
4. **Edit goal** to change the outcome, adjust sessions or clear it. A workspace keeps one active goal per assistant account. A new goal invalidates previous drafts. An offline session or changed sign-in stays out of the plan. Clearing a goal leaves agents running.

Geni never treats an idle agent as proof that your goal is complete. Check the results in the original sessions. If you have no shared sessions, use **Delegate** or start a task in **Agents** first.

## Keep work and personal accounts separate

You can use several Claude Code or Codex accounts without opening Geni. In **New task → Agent**, choose **+ Add Claude Code account** or **+ Add Codex account**. You can also use **Settings → Agents → + Account**. Complete the provider’s sign-in once on that computer. Select the account for a new task. After it starts successfully, Togle remembers the choice for that agent and folder. Other sessions stay with their own account.

Open **Settings → Agent accounts** on desktop. Togle lists the sign-ins it can see on connected devices. Verified matches from the same provider appear together. A sign-in can span several devices. Uncertain matches stay separate, even when labels look identical. You do not have to name profiles, choose folders or link usage limits to see the list.

If work and personal sessions need separate visibility, choose **Geni workspaces** in Agent accounts. A workspace sets which AI helps you and which agent sessions it may see. Grouping sign-ins never gives a workspace more access.

| Choice | What it controls | Example |
| --- | --- | --- |
| Togle account and Devices | Which computers and phones can connect | A work laptop and a personal phone |
| Geni’s AI connection | Which service receives requests from this workspace | A company ChatGPT plan for Work, a personal API connection for Personal |
| Agent profile | Which signed-in worker runs a task | Claude Code · Work on the laptop |
| Shares usage with | Which workers draw from the same allowance | Two profiles that use the same subscription |

1. **Connect the AI you want to use.** Under **Settings → Accounts → Manage AI connections**, choose **Add ChatGPT** or **Add API key**, then give the connection a distinct name. You can add Work without switching Personal. Use **Manage → Use as default** only to change the default for Togle. The original Geni follows Togle’s AI settings. A named workspace uses one chosen connection for chat, replies, screenshots and background suggestions. You can use the same connection in two workspaces if it is appropriate for both.
2. **Add another sign-in if needed.** On the desktop running the agent, choose **Claude Code** or **Codex** under **Add another account**. Togle creates a separate profile and opens the agent's own sign-in. Complete the provider's prompts. Your existing sign-in stays in place. Expand **Nickname or existing folder** only to customize the label or use a configuration you already have. Additional Codex profiles use Chat. Finish active turns in those profiles before quitting Togle. You can also select a profile in New task and remember the choice for that folder.
3. **Create Work.** Choose the company AI connection and the work profiles on each device. Add only sessions you intend this AI to see. For a recognized sign-in, older sessions with no recorded identity stay out unless you choose **Include older sessions**. A worker that cannot report an identity is grouped by installation. Use a dedicated installation for that account.
4. **Create Personal.** Choose its AI connection and personal profiles. An agent profile can belong to one active workspace at a time. Use the workspace name in the panel header to switch. To change a profile’s assignment, remove it in **Edit agents** first. You can keep using the ordinary Agents list throughout.

Named workspaces have separate goals, chats, memories, skills, calendars, jobs, policies and phone access. They can run at the same time while the desktop is open. The count in the header includes items in other workspaces you can access. **Pause** applies to the selected workspace. Finish a live meeting before switching on the desktop.

Your first named workspace sets aside the original Geni. Archive every named workspace to return to it. **Restore** reopens an archived workspace with the original AI account and available profiles. Returning or restoring keeps saved content, pauses pending jobs and leaves phone grants and AI suggestions off for review. Archiving leaves the underlying agent sessions and files intact.

**If an account changes**, the original Geni keeps separate stores for different AI sign-ins and routing choices. A named workspace asks for its original sign-in. Replacing a named API key creates a new identity, even if the label stays the same. To keep access to the old workspace, add a separate connection before changing credentials. Replacing the default key keeps a connection used by a named workspace. If you explicitly remove an archived workspace’s connection, you cannot restore that workspace with a newly added connection, even if it has the same name. A worker sign-in change can block replies, queued messages and scheduled calls. Check the sign-in on the computer that runs the agent before approving it again.

Togle uses account details the agent reports to compare sign-ins. **Verified sign-in** means the agent exposed enough identifiers to compare accounts. **Sign-in detected** is a weaker match. If a provider reports only the same email and plan for two organizations, Togle cannot distinguish those organizations from that information. Use separate agent profiles. A workspace limits what Geni can use. Device permissions, the manual Agents view and access to files and mail inside a worker remain separate controls.

## Suggestions, workers and cost

Type `/settings` for assistant preferences. Local checks use pending requests, overlapping work, deadlines, available reports and account limits. **AI suggestions** is optional. It lets Geni send a short summary of changed work to the background model to prioritize decisions. It skips unchanged evidence, active calls and known budget limits. Geni spaces these checks at least ten minutes apart during normal use and can reuse the last suggestion after reopening with the same connection. Interactive questions, automatic meeting replies and delegated work can each consume tokens.

When a plan runs low and another approved worker has a recent reading with room to spare, choose **Review delegation**. Select the sessions and check the target computer and timing. A linked release meeting can also offer a one-time check 15 minutes before it starts. Both choices open a review. Only confirming the review sends or schedules the request.

In **Agent accounts**, choose the agent's **Permissions** to set a work folder. For a remote device, enable starting tasks in the desired shared folder on its host. Use the same **Shared project label** only for folders containing the same work. Under **Nickname and shared limits**, **Account name** is a display label. Verified matches count once across devices. For other matches, use **Shares usage with** only when the profiles are billed together. Select Geni there if the worker shares the manager’s allowance. Review **Confirm sign-in and save** before allowing automatic selection or company inbox checks.

Open **Usage & reserve** to inspect reported limits, reset times, usage and cost when available. The default reserve is 10%. Shared plans use the tightest current window. A remaining percentage describes that plan only. It cannot predict the cost of a task or compare the number of tokens on two different plans. The reserve applies to new delegated calls. It doesn't interrupt ordinary agent work.

| Task | What to review |
| --- | --- |
| `/delegate` | Choose the sessions to check. A release check sends their titles and statuses plus instructions to investigate missing evidence. Pick a fixed worker or allow selection among approved workers with a current allowance above reserve. Geni favors more headroom, then less concurrent work. Recent starts count even before the worker’s first update. |
| `/task` | Give a custom instruction to one worker. Check its folder and any metered or unknown usage before starting. |
| `/inbox` | Select a trusted worker with existing work-mail access and enable **Company inbox** in its settings. This reserves it for inbox calls. Try `/inbox weekdays 08:30` to review a recurring check. When several workers qualify, choose which one has the right access. Geni asks the worker for urgent decisions, short summaries and draft replies. You can copy a draft or create a to-do. |
| `/schedule-agent` | Review a one-time or weekday run in the selected desktop's time zone. Open **Tasks → Scheduled** for status, next run, pause or removal. A pre-meeting check has its own time. A later calendar edit does not move it. |

Automatic routing and scheduled work require recent subscription readings. Unknown or separately billed usage is ineligible. A call scheduled after a reported reset still needs a fresh allowance at dispatch. The desktop app must be running, connected and able to reach the selected worker. Missed runs are skipped. Review an unconfirmed delivery in the worker before trying again. Geni can reuse an active check or a recent unchanged result, including when you picked the same sources in a different order. Release reports can be reused for 15 minutes and on-demand inbox summaries for two minutes. A reused report is not a fresh mailbox scan.

Geni doesn't connect directly to mail or send email. The inbox instruction requests read-only work and a structured report without message bodies. Togle limits the fields it imports and ignores unstructured inbox output. The worker still has its own permissions, conversation, tools, device-sharing rules and data handling. Use an approved worker with restricted access. Check the report before acting.

## What Geni learns

Open **Settings → Assistant settings → What Geni remembers** or type `/memory` on desktop or phone. Try “Remember that I want blockers first” or `/remember Keep meeting replies to one sentence`. Check where it applies and select **Save preference**. You can edit or forget individual preferences. Up to five relevant hints can accompany an AI request. Your current instruction takes precedence.

**Learn my habits** is on by default. The desktop tracks your choices across this computer and its authorized phones. It includes relevant preferences when you ask Geni a question. The following examples show when something changes.

| What you do | How Geni adapts |
| --- | --- |
| Ask twice for shorter answers or for bullets | Geni adjusts that mode’s responses. When the corrections follow two uses of the same skill, Geni adapts just that skill. A contrary correction retires the old default. |
| Return to a project and choose the same worker | Related decisions move up among equally urgent items. An approved, familiar worker can break a tie on allowance and workload. |
| Repeat a request three times across at least two days | Geni offers a draft skill. For similar reports such as “List open decisions for ‘Pricing’” and “List open decisions for ‘Mobile’”, a single quoted name can become `{input}`. Choose **Review skill** to edit and save it. |
| Reuse a skill successfully | Frequently used skills move up in `/`. If two successful runs used the same reads, Geni prioritizes those sources of fresh evidence next time. Editing the skill starts a new pattern. |
| Complete the same manual check around the same time on three weekdays within three weeks | **Review schedule** proposes a weekday run with the same worker and sources. If a matching schedule is at least 45 minutes away from the new routine, **Review new time** lets you change it. Missed jobs are flagged. |
| Choose the same meeting length, calendar, sessions or reply setting twice | Geni can prefill a duration and connected calendar, suggest sessions for a recurring meeting and remember the reply choice. Your usual display is marked. You still choose what to share and whether to record each time. |
| Dismiss three background AI suggestions in seven days | Geni slows those checks to at most once an hour while that pattern holds. Urgent local decisions still appear. |

Use **Why this?** to inspect a suggestion. **Ignore** stops using a pattern. **Forget** removes it. Turning off learning pauses both collection and use of preferences. **Reset memory** clears this account’s learned habits and saved preferences. Your conversations, saved skills and schedules remain available. Clearing the agent chat also removes its draft skill suggestions.

Geni stores up to 20 explicit preferences. Learned choices expire after 90 days, with up to 12 samples per pattern and 64 patterns per account. The learning record keeps counts, times, choices, identifiers and fingerprints. It omits transcripts, screenshots, mailbox contents, raw instructions and tool results. Drafts use existing user messages or reviewed report titles while they are available. Chats, reports, meeting history and recordings have their own storage. Saving a preference or repeating an action never grants access, starts a job, sends an invitation or turns on recording.

## Make a skill

Type `/` to see the skills available here. Choose **Create skill** and give it a name, shortcut and instructions. For example, save `Get updates from {input}` as `progress`, then use `/progress Claude`. The same skill library is available on a connected phone. Edit or delete a skill under **Skills**. A saved instruction does not add permissions or authorize future calls.

## Use a phone

1. Choose **Add device** on the desktop. On an unpaired phone, open the **Ask Geni** tab and scan the QR code or paste the invitation. Device sharing must be available for the account and both apps must support Geni. The existing phone **Agents** tab has **Add device** and **Agent usage**.
2. Allow actions and chat replies for the phone. On the desktop, open **Settings → Assistant settings → Phone access**, select the phone and review the grant.
3. On the phone, open the **Ask Geni** tab. A single authorized, online desktop can be selected on first use. Choose the desktop and, when multiple workspaces are available, ask “Show workspaces” to switch. Your choice on the phone is independent of the desktop. If a chosen desktop disconnects, Geni waits for it or for you to choose a different one.

Grant access only to a trusted phone. Repeat the grant in each workspace you want to share. Access includes shared agents on other computers, Geni goals and history, preferences, habits, skills, reports, to-dos, preparation, calendar details and guest addresses. The phone can use the desktop's AI, review actions, change YOLO, schedule calls and edit meetings. Its ordinary personal to-do list remains separate. Revoking the Geni grant stops new requests and clears its pending to-do queue and pauses schedules created by that phone. Review any work already started in Agents.

## Prepare and run a meeting

**Before.** Type `/meetings`. Schedule in Togle, select a connected calendar or prepare without a date. In the Rust apps, the agenda uses the time zone of the device where you’re viewing it. A recurring check still uses the clock of the computer that runs it. In **Agents & sessions**, pick a group or individual conversations. Ask about the goal, use `/agenda` or `/risks`, then follow up from either device. Prepared answers keep their original wording. A new question reads fresh evidence. **Message an agent** opens a separate review. Connecting a source sends nothing to it.

**Start on desktop.** Get everyone’s agreement before taking notes, recording or sharing information. Choose the transcript alone or a specific display. Starting from a prepared event brings its brief into the call. When a display is selected, a snapshot can go to the configured vision model with a request or automatic reply. A disconnected screen is never silently replaced. Turn off monitoring or pause Geni to stop sampling.

**During the call.** Select **Add sessions** under **Context for Geni** to compare additional work, including on other computers. Those choices carry through to follow-up. Only the separate sharing controls send a transcript. Use the Geni composer for private questions. Turn on **Suggest reply** for a private draft after a participant asks a question. If you are editing, a new suggestion waits. It never speaks or sends the draft. Use **Screenshot** or the configured Show key (F8 by default) to preview a capture, then choose Geni or one agent. **Record audio** asks for separate confirmation. Stop the clip without stopping notes. Recordings are stored encrypted on the desktop. Under **Recordings**, play or delete individual clips. You can also ask Geni to find a saved meeting recording. It sees the title, time and duration. Playback and deletion each require review on the desktop. Deleting a saved call also removes its clips.

**After.** Check which sessions changed, ask for the next steps or compare the decision with agent work. Read each proposed handoff before sending. With meeting history off, the last transcript is available for follow-up until another meeting begins. Explicitly saved recordings have a separate lifetime. Live and follow-up chat stay out of synced Geni history. The phone has no live call interface. A message, image or transcript you deliberately share with a worker becomes part of that worker's own context.

## Check a calendar through an agent

Ask Geni to “set up my calendar agent” or open **Meetings → Calendars** on the desktop. Pick a CLI profile that already has a calendar MCP connection and choose **Check calendar**. You can use your email agent’s profile or a different profile. Pick each work or personal profile separately, even if they share a folder.

A check reads the primary calendar from yesterday through the next seven days. You can refresh from a paired phone. A successful first check on a subscription profile with a current allowance lets you enable **Check every 30 minutes**. The host needs to be running, online and above its usage reserve. Each check uses the CLI profile’s allowance. Togle leaves automatic checks off initially and keeps metered profiles manual. A missing or ambiguous MCP sign-in or an invalid response stops recurring checks for that connection. A temporary service error leaves the next scheduled check in place. Previous findings and meetings are retained.

Meetings from an agent are read-only. Use the original calendar to change an event or send invitations. In **Agent profiles**, explicitly choose which verified profiles can provide preparation sources. Disconnecting stops checks and removes imported events from the agenda. In the Rust desktop app, use **Remove agent** in **Meetings → Calendars** or in **Tasks → Scheduled**. Togle keeps the preparation for meetings you worked on.

### How service checks work

Each check starts a private background session on the selected host and CLI profile. No separate Togle sign-in to the service is needed. Togle supplies a JSON-RPC request and asks the agent to use its connected MCP tools. Inbox uses `inbox.list` with a service name and a limit of five decisions. Calendar uses `calendar.list` with the UTC time range and a limit of 32 occurrences. The agent must return one JSON response with the matching request ID. See the [request format](../src/shared/agent-request.ts) and [reply validation](../src/main/geni/agent-reply.ts).

Togle checks the response before updating local records. A missing or malformed reply leaves earlier records intact. A partial calendar can add or update meetings, and only a complete check can remove missing meetings within its range. The agenda flags partial, stale and out-of-range results. A changed calendar ID stops automatic checks. Review the account in the CLI and reconnect it in Meetings.

These are read-only instructions to the CLI. The CLI and its MCP server enforce tool permissions. Use read-only access for these connections where available. The agent can make mistakes, and the CLI may keep its own session history. Togle cannot independently confirm that the agent retrieved every event. Check the original service for time-sensitive decisions.

## Optional direct calendar setup

A local event needs no calendar account. To send invitations from Togle, connect a provider directly from **Meetings → Calendars** on desktop. Enter your registered desktop client details there, or set the following environment variables before launching Togle. Use your organization's approved registration. Never put credentials in a skill, chat message or source file.

| Calendar | Registration |
| --- | --- |
| Google Calendar | Enable the Calendar API. Use a [desktop OAuth client](https://developers.google.com/identity/protocols/oauth2/native-app) with a loopback callback on `127.0.0.1`. Provide `TOGLE_GOOGLE_CALENDAR_CLIENT_ID` and, if required, `TOGLE_GOOGLE_CALENDAR_CLIENT_SECRET`. Togle requests [calendar events access](https://developers.google.com/workspace/calendar/api/v3/reference/events/insert). |
| Outlook Calendar | Register a desktop public client with the [localhost redirect URI](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url), `http://localhost`. Set `TOGLE_OUTLOOK_CALENDAR_CLIENT_ID`. Togle uses the [authorization code flow with PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), `offline_access` and the delegated [Calendars.ReadWrite permission](https://learn.microsoft.com/en-us/graph/api/user-post-events?view=graph-rest-1.0). |

Sign in using the system browser. Togle uses a temporary local callback port. **Sync now** checks the primary calendar from yesterday through the next 60 days. Recurring instances, invitations owned by someone else and some special events are read-only. Calendar changes with guests require confirmation of notifications. The calendar gets the event details. The private brief, agent sources, transcript and Geni chat stay out of invitations. Disconnecting removes unprepared imports and keeps local preparation. If an update is uncertain, sync and check the provider before trying it again.

## Data and verification

Geni saves its account bindings, assistant names, settings, goals, conversations, learning records, preparation, skills, job history and review receipts in the desktop's encrypted app storage. Use **Clear this chat** in settings to clear a saved conversation. The connection chosen for a request can receive relevant session information, tool results, meeting excerpts and any selected image. The manager does not need the worker's own sign-in. Review the permissions and retention settings of each provider and worker, especially for workplace data.

For design review, [build the prototype](prototype/README.md#build-and-check) and open [one page](prototype/index.html) for desktop and phone. It includes the [first-use draft](prototype/README.md#step-0--connect-ai), [Scheduled in To-do](prototype/index.html#scheduled) and [terminal layouts](prototype/index.html#terminal) with sample data.

For development, run `npm run typecheck`, `npm test`, `npm run test:geni:ui` and `npm run test:give` from the desktop checkout. For the phone, run `npm --prefix mobile run typecheck`, `npm --prefix mobile run lint` and `npm --prefix mobile test -- --runInBand`. Tests use isolated accounts, provider responses and device fixtures. The desktop flow uses the built renderer. The Give test runs the real bridge and agent runner against a local model fixture and a stand-in worker. Calendar sign-in, OS capture permissions and physical device audio need separate testing in the target environment.

The [operation catalog](../src/shared/geni-operations.ts) defines individual reads and review requests. [The host](../src/main/geni/host.ts) checks ownership and permissions. [The model adapter](../src/main/geni/tools.ts) exposes only operations relevant to the current mode and device. A saved skill uses that same interface.
