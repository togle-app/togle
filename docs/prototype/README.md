# Togle prototype

Open [index.html](index.html) for the workspace, [Two computers](index.html#two-devices), [Calendar](index.html#calendar), [Export design review](index.html#meeting-prep), [Meeting sources](index.html#meeting-sources), [Inbox](index.html#inbox), [Maya’s email](index.html#email), [Scheduled](index.html#scheduled) or [Terminal](index.html#terminal). Desktop, Phone, Both and the Windows examples share this page. The toolbar outside the device frames controls the preview. Reload or use **Reset prototype** to start over.

The preview renders Togle’s desktop Shell and the mobile Workspace using the open-source app components. The mobile version runs through React Native Web. Native device services, accounts and agent data use local fixtures. This is a design preview. Production adapters, permissions and storage are unchanged.

## Calendar and one Geni chat per meeting

Open the [calendar](index.html#calendar) or jump to [Export design review](index.html#meeting-prep). Both links start with sample AI connected. To try notes without AI, reset and open [Meetings](index.html#meetings).

**Prepare** is an action in the meeting. One conversation follows this occurrence from preparation through live help and follow-up. It can use several existing agents. No new CLI profile or worker is created.

1. **Find time.** From Tasks, open **Ask Geni** and ask [“What’s on my calendar today?”](examples/calendar-chat.png) or “Am I free at 10 AM today?” Choose an event or **Schedule here**. [Calendars](examples/calendar-settings.png) lets you hide a calendar, sync it or change its connection. A hidden calendar still counts toward availability.
2. **Schedule or move.** Try “Schedule a release review with Maya tomorrow at 2 PM”. Geni fills in the event for review. In the export review, ask “Move this meeting to 11:30 AM”. Try [the next opening](examples/calendar-conflict.png), then review who would receive the change. The conversation stays with the event. Next week’s export review opens a fresh chat.
3. **Prepare.** The [brief](examples/meeting-brief.png) combines Storefront’s test status with Maya’s deadline. Ask “Has the UTC fallback passed?” Select [2 sources](examples/meeting-sources.png) to edit the selection. After a new Inbox check, **Work email updated · Refresh brief** replaces the old deadline. Geni excludes stale excerpts from a new call until refreshed. Volunteer planning offers only Personal sources.
4. **Start notes.** Ask everyone for permission. The sample starts with the prepared sources selected. Review them, uncheck any you want to leave out, or turn off live answers and take notes alone. Enabling Geni later starts with the transcript alone.
5. **Ask in private.** In [Geni live](examples/meeting-live.png), try **What should I say?** and “What did I ask before the call?” To check with an agent, open **Geni live** above the input and choose **Storefront**. Ask “Did the test finish?” Only that question goes to the agent. The next message goes back to Geni. **Use with Geni** includes the result in this call.
6. **Follow through.** Choose **Stop**. Ask “What did Geni suggest during the call?” or open **Earlier in this meeting**. Accept the [follow-up](examples/meeting-recap.png) with **Add to Tasks** here or under **Tasks → Suggested**. Both paths create the same task once.

The [phone agenda](examples/calendar-phone.png) shares event edits, [preparation](examples/meeting-phone.png), the recap and accepted tasks with the desktop. Only the desktop that captured the call shows its transcript, marks, private questions and follow-up chat. **Quick notes** creates a local event on confirmation. Reset clears the sample.

### Try several agents in one meeting

Open [Meeting sources](index.html#meeting-sources) or ask Geni “Add email agents” in the meeting chat.

1. Choose [Email](examples/meeting-sources-email.png) and **Add all** to include the Work, Support and Releases mailboxes. Each row shows the agent’s CLI and address. The Personal mailbox belongs to the volunteer meeting.
2. Switch to **Coding**. Find “Export API” by name or search for “codex api-server”. Select it or press Enter on a single result. A filter never clears earlier picks. On desktop, ↑ and ↓ move between results. Escape clears a search before closing the picker.
3. Review the exact summaries on the right. On [phone](examples/meeting-sources-phone.png), tap [Selected](examples/meeting-selected-phone.png) to review or remove items. **Clear all** leaves just the invitation. **Cancel** discards the edit.
4. Choose **Update brief** and ask “What do my email agents say?” Only committed changes appear on the paired device. During a call, expand **Live transcript** and use **Edit sources** for changes that apply to this call alone.

### Implementation notes

The preview uses the existing Togle components and runs the [desktop Planner](../../src/main/geni/planner.ts) against an [in-memory calendar service](fixtures/calendar-host.js). Both devices use the app’s [request and event validation](../../src/main/geni/validation.ts), [time zone conversion and conflict checks](../../src/shared/geni-logic.ts). It uses the desktop’s date and time zone with a sample clock set to 9:15 AM. The [production calendar adapter](../../src/main/geni/calendar.ts) supports primary Google and Outlook calendars. Work on Outlook and Personal on Google are sample assignments.

The app uses the following rules for real meetings.

- Each calendar occurrence has a stable local ID. The [calendar adapter](../../src/main/geni/calendar.ts) verifies the connected account. Edits check the event version, and Geni shows a review before writing to the calendar.
- Preparation, live questions and follow-up appear in one conversation. The [private history](../../src/main/geni/call-history.ts) stays in the capturing desktop’s memory. It expires after an hour of inactivity following the call. A saved recap or task is a separate, explicit action.
- Enable Geni for live answers on the capturing desktop and choose which sources may contribute to this call. With none selected, Geni can use the transcript alone. The [host](../../src/main/geni/host.ts) checks access, profile and source versions again before using earlier context.
- The [source picker](../../src/renderer/src/MeetingSources.tsx) supports up to 12 shared agent sessions and 24 Inbox reports. Calendar access limits the choices for each account. Suggestions affect their order. Saving checks for edits from another device.
- Asking an agent sends the typed question to the selected profile. Use **Use with Geni** to include the answer. Meeting sources, transcripts and chat stay outside calendar invitations.

Calendar providers, guest lookup, AI replies, agent checks and audio are simulated. The preview checks the owner’s schedule only. It does not check guest availability, send invitations, perform sign-in, use the microphone or contact a model. The example phrases exercise scripted intents.

## Background agents in Inbox

Open [Inbox](index.html#inbox) on [desktop](examples/inbox-guide.png) or [phone](examples/inbox-phone.png). A background agent stays available even when every update is handled. The number beside its name counts open updates. Open **Tasks** for task conversations and **Agents** for terminals.

1. Choose **Email · Work** to chat with the agent directly. Ask “Did Leo reply?” and select his message. The Work email agent looks after both Leo’s and Maya’s threads. Each keeps its own drafts.
2. Open [Maya’s email](index.html#email) to see her request alongside the agent’s recommendation. Ask “Why did you flag this?” Choose **Draft reply**, then type “Make it shorter”. Each answer can be copied individually. The example keeps all drafts private.
3. Choose **Mark handled**, then **Schedule** in the chat header. The history links each weekday check to the message it found. Close history and choose **… → Run now** on **Work email**.
4. The first manual check simulates a follow-up from Maya moving the deadline to 4 PM. The Inbox item reopens. Another check reports no new messages. The earlier draft stays intact.
5. Open **Work email** in [Scheduled](index.html#scheduled) and choose **Chat with email agent** on a report. The discussion follows you between desktop and phone. Unsent text in the input stays on the device where you typed it.
6. Select the Jira update about **EXP-42**. **View task** opens the linked task. **Open Storefront session** takes you to the coding work in [Tasks](index.html#tasks). Opening any background chat leaves the session list unchanged.

With Geni connected, ask “Check my work email” and use **Chat with email agent**. “Talk to my email agent” uses the last matching report or asks which profile you mean. “Talk to my personal email agent” names a profile explicitly.

The six sample background agents include four with scheduled checks. **Email · Support** and **Email · Releases** answer on demand. Choosing either in a meeting leaves schedules and unread counts unchanged. The preview stores their conversations in memory and clears them on reset or reload.

## One place for every profile

Work and Personal are names on the sample profiles. **Tasks**, **Agents**, **Inbox** and **Meetings** include both. **Ask Geni** stays in chat. Choose **Both** on a wide display to compare two views of the same sample data.

1. In [Tasks](index.html#tasks), select **Fix time zones in CSV exports**. Expand **Related messages and meetings** to see Maya’s Slack question, her email and the Export sync decision.
2. Follow the Slack question into [Inbox](index.html#inbox). Choose **Mark handled**, then **View task · EXP-42**. The task stays open. **Mark as done** changes its state in Togle only.
3. Open **Export sync** in [Meetings](index.html#meetings) or use **Open agent** to see the Storefront terminal. Both link back to the same task.
4. In Inbox, open Sam’s Personal email. Select **Make task** and check the other device. The new task appears once. Reopening the message shows **View task**.
5. With ChatGPT or an API key connected, try “Open EXP-42”, “Show Inbox” or “Show my profiles” in chat.

The [design notes](first-use-research.md#how-one-item-stays-connected) describe the proposed persistent links. This prototype keeps changes in memory. Opening related items never grants a worker access to another profile.

## Tasks

Open [Tasks](index.html#tasks) and choose **Both** to compare [desktop](examples/tasks-list.png) and [phone](examples/tasks-phone.png). The same review component runs inside each app’s existing navigation. Task records, answers and assignments are shared in memory. Drafts, list filters and selection are local to each frame.

- **All** lists saved tasks and accepted follow-ups. In **Important**, choose **Plan the team dinner** to see a finished reply on Work laptop using Codex · Personal. **Ready for review** leaves the task open. Choose **Mark as done** to move it to **Resolved**, then **Undo** or **Reopen task** to bring it back.
- Open **Write the release notes**. On both screens the dots stay still and the colored stroke turns around the ring. With reduced motion, the stroke stays still too. A single progress line changes in place until the final answer arrives. A status change moves the row to the top of its group. A progress update leaves the order alone. The other frame keeps its own selection.
- In [Two computers](index.html#two-devices), compare the [two task lists](examples/two-computers.png) and choose **Filter tasks → storefront**. The laptop and Office Mac use different paths for that project. Add **Office Mac** to [isolate that device](examples/project-and-device.png). Clear either tag to broaden the list. Matching folder names only affect filtering. Each session, its terminal and its permissions belong to its original computer.
- Open **Review storefront translations**. Its blue working indicator accompanies a temporary update about the German checkout labels. The Mac shares the conversation for reading. Choose **Open agent** to see where to continue. **Open task** returns to the same conversation and filters.
- **Suggested** includes available meeting follow-ups. Search finds items inside folded groups. Filter by **Needs input** to review pending decisions without sending an answer.
- Press Enter to save a task, or use **+** to start with an agent or schedule it. The review opens with your draft filled in. On desktop choose a device and account. On a connected phone tap the chosen agent to see the other profiles.
- For a sample handoff, choose **ChatGPT connected**. Open **Review the onboarding copy** on desktop, choose **Start with an agent** and pick **This computer**. Open that task on the phone and choose **Mark as done**. Both lists update.

## Scheduled

Open **Tasks → Scheduled** on either device. Choose **Schedule a task** here or in the **+** menu in All. Review the agent, time and recurrence before saving.

- Each row shows the task, how often it runs and when it runs next. Search filters the schedules.
- Select a row for its history. Open **…** for **Run now**, **View history** and **Pause** or **Resume**. **Run now** adds a sample result. The phone and desktop use the same example data.
- Create or change a task in **Ask Geni**. Try “Review storefront changes every weekday at 9 AM”, “Move Review storefront changes to 10:30 AM” or “Remove Review storefront changes”. Confirm in chat to update the list. Cancelling keeps it unchanged. The default demonstration uses Work Codex on Work laptop. Try “Have Personal Codex review volunteer changes tomorrow at 10 AM” or “Have Claude Code review the changes tomorrow at 10 AM.” Check the confirmation and history for the target. Rescheduling keeps the same profile and device.

Work email, Work Slack mentions, Work Jira tickets, Personal email, Check-in and Morning brief have simulated past runs. The preview uses the computer’s local time and never schedules real work.

## Agent usage

Open [Two computers](index.html#two-devices) and select [Agents](index.html#agents). Choose **Agent usage** beside the desktop heading or expand it on the phone. [Both screens](examples/combined-usage.png) show 51,152,876 recorded tokens over seven days. Expand **By agent** to see the split between Codex and Claude Code. The breakdown below keeps each computer and profile separate. Select Personal for its allowance and local reset time. Expand Work for exact tokens and both limit windows.

Only compatible measurements from connected computers with sharing enabled contribute to the total. A percentage describes a limit on that account. Adding those percentages would give a misleading figure. All example readings are fictional.

## Agents

[Agents](index.html#agents) keeps the device list, all sessions, account controls and usage. On desktop, the gear opens **Settings → Devices**. On a phone, tap the active tab again to return to the list. A selected session opens in Terminal. Only a session with a linked task offers **Open task**.

## Terminal

In [Tasks](index.html#tasks), select **Fix time zones in CSV exports**. Choose **Open agent** to see its terminal in **Agents**, or jump to [Terminal](index.html#terminal). Choose **Open task** to return to the conversation with the same draft. Select **Both** to compare the two devices. The offline preview shows sample output and never starts a shell.

In the app, the primary pane belongs to the selected session on its original device and account. Additional panes start in that session’s working directory. Only extra panes and tabs have a close action. If the device shares only the conversation, Agents explains what’s needed to open its terminal.

- The task conversation shows the device, account, current status, user messages and replies. Use **Open agent** for terminal input, usage and session controls. An attachment in a sample reply shows the filename only.
- **YOLO** starts off. Enabling it requires confirmation and affects only this session. The desktop and phone share the setting. No real commands run in the preview.

- On desktop, select a pane to show its controls. Split it into columns or rows, expand it or restore it. Drag a divider to resize, or focus it and use the arrow keys. Double-click a divider for an even split.
- On the phone, tap the terminal to focus the input. Use the tabs at the bottom to switch between those same panes one at a time. Use **+** to add a terminal or **×** to close the selected extra pane. Choosing **Open task** preserves the pane selection. Each device keeps its own focus.

Try [a Codex follow-up](index.html#agent-question), [a terminal prompt](index.html#agent-wait) or [app sign-in](index.html#agent-connect). The [desktop and phone views](examples/question-both.png) share the same question. Pick a suggestion or type your own response, then send it. For a terminal prompt, choose **Open agent**. Sign-in uses sample data and never opens an external page.

## Step 0 · Connect AI

**Draft for review before the first skill.** Click **Ask Geni** on a desktop with no AI connection. Togle displays a local message in the conversation.

> **Geni**
>
> To get started, connect your ChatGPT account or add an API key.
>
> **Set up AI →**

The message needs no model call. The input and skill picker appear once the current workspace has a usable connection. A Togle sign-in or a worker’s CLI profile alone does not satisfy this check.

1. **Set up AI** opens **Settings → Accounts** and focuses **Sign in with ChatGPT**. **Use a key** is in the same section. On a narrow window, Accounts fills the available space.
2. Sign-in and key entry belong in Accounts. The prototype uses a sample key and simulates verification. It accepts no credentials.
3. On success, Togle restores the previous tab and unsent text, then focuses the conversation. Geni asks what the user needs. No skill runs automatically.
4. Cancel returns to the message. A failed attempt leaves Accounts open with a retry and the other connection method.

| Starting condition | What the user sees |
| --- | --- |
| ChatGPT or API key connected | Chat opens immediately. |
| Sign-in expired | **Reconnect ChatGPT** in the existing conversation. |
| Desktop offline | **Try again** checks the desktop and preserves its previous account state. |
| Phone paired to a desktop without AI | Geni names the desktop and explains how to connect there. The user can switch to an already connected desktop. If they stay, chat becomes available when desktop setup succeeds. |

In the app, wait for both account checks to finish before deciding that no connection exists. An unreadable workspace or failed lookup needs recovery help. Avoid asking users to add another account while the state is unknown.

## Agent profile examples

Use the existing preview menu or open a starting point below. These examples assume Geni’s AI is connected. Choose **Check my email** in each chat or ask “What is my next meeting?” Everything uses fictional accounts.

| Starting point | Try this |
| --- | --- |
| [No profiles](index.html#no-accounts) | Sign in to the sample Codex profile to resume the request. Try “I don’t have one” or “I already use multiple accounts” for other paths. |
| [One profile](index.html#one-account) | See a private result from Work. Ask “Check my personal email” to try linking a missing profile. |
| [Multiple profiles](index.html#multiple-accounts) | Choose Work, Personal or Both. Ask for the other profile in the same chat. Each result names its source. |
| [Check failed](index.html#unknown-accounts) | Retry to find the existing profiles. No new sign-in is required. |

The preview simulates successful provider sign-in or discovery of existing profiles. It never opens a real login, reads a configuration directory or accesses an inbox. In **Both**, sample sign-ins are shared with the paired phone. A choice applies to the current request and direct follow-up. The two windows keep independent chat histories. Switching preview scenarios clears the sample chat.

### The same CLI on two computers

With [multiple profiles](index.html#multiple-accounts), ask “Show my profiles” and “Do my Work Codex profiles share a subscription?” The two devices have similar labels. Geni asks whether the limits are shared. Choose **I’m not sure** to leave the setting alone. A confirmed choice is a sample usage preference. Asking again makes the distinction clear and offers **Review shared limits**. Both profiles remain available either way. No service verifies a subscription in this demo.

See [recognizing a profile on several devices](first-use-research.md#recognizing-a-profile-on-several-devices) for the actual provider limitations.

## First conversation

[Research and design for Work and Personal](first-use-research.md) proposes reusing each agent profile’s existing connections for meetings, email and communication. Those examples are for review. The [current chat preview](index.html#geni) supports these scripted examples.

- Connect a sample account on **Tasks**. Reply “Yes” or ask “What’s waiting for me?” to review outstanding requests. On the phone, Geni explains where to review command permissions on Work laptop.
- Ignore that suggestion and say “Help me set up a Jira agent.” Geni asks for the missing profile. Try “Use my work Codex profile to check Jira every morning” to skip that question. The example stops before setup or scheduling.
- To try another opening, reset, select **ChatGPT connected**, go to **Meetings** and open **Ask Geni**. To see the general question, switch the phone chat to **Office Mac**, where the example has no session list.

## Review

Use the preview menu above the app to try these cases. **Fail next attempt** makes one verification fail. **Both** shows the paired views on wide screens. After connecting, ask “Show scheduled jobs” to open Scheduled directly.

**Guide** includes three Windows screenshots from the open-source Geni UI tests and examples of Meetings, Inbox and Scheduled. The preview uses scripted chat responses. It does not run skills, contact services or start jobs.

## Build and check

The preview bundles are generated locally in `docs/prototype/out`. This checkout needs the app’s desktop development dependencies. On a fresh checkout, run these commands from the repository root.

```sh
npm ci
npm ci --prefix docs/prototype
npm run build --prefix docs/prototype
```

For a single portable file with both devices and the walkthrough images, run `npm run portable --prefix docs/prototype` and open `dist-prototype/Togle.html`. To run the same checks on the export, use `npx electron docs/prototype/verify.cjs --portable`. The verifier blocks requests for other files and web resources.

Open [index.html](index.html) directly in a browser. Rebuild after changing an app component. To run the relationship and routing tests, rebuild and run the Electron interaction checks, use `npm test --prefix docs/prototype`. The checks use sample data, block network traffic, and exercise desktop and phone widths without a physical phone.
