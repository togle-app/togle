# Togle Astra

A standalone product design for the Rust desktop and mobile workspaces. Open [the prototype](../../../dist-prototype/togle-astra-design.html) locally in a modern browser. It runs from a file URL. The existing Togle prototype and native apps have separate entry points.

From the open-source repository root with the usual development dependencies installed, build the file and run the complete set of model tests.

```sh
cd docs/prototype/astra
node build.mjs
node --test
```

The build includes the Togle and Geni artwork, two embedded fonts, CSS, one bundled script and a readable copy of the case catalog. It writes only the Astra HTML under the ignored `dist-prototype` folder. It never replaces `Togle.html`.

## Simple setup and app actions

[Start with one request](../../../dist-prototype/togle-astra-design.html#try/control-setup) in the first-launch panel or Today. Ask “Open Claude, ChatGPT and Antigravity for Work and Personal”. **Set up agents** also works from Jump to and Agent profiles. The preview recognizes example phrases. A provider name identifies a tool, and each profile is resolved on the computer. Work and Personal are example labels. This example maps ChatGPT to Codex and uses the current agy terminal sign-in only once. An isolated second Antigravity login is unavailable.

- [Choose profiles directly](../../../dist-prototype/togle-astra-design.html#try/control-manual) or [preview a provider sign-in](../../../dist-prototype/togle-astra-design.html#try/control-login). Sign-in happens in a separate owner step. Installing software, changing defaults, sharing data and submitting a prompt remain separate choices. Ready sessions can open while another provider waits for sign-in. Repeating the request returns directly to the first matching session. Completed launches stay open if setup is stopped.
- [Open two Claude profiles in one folder](../../../dist-prototype/togle-astra-design.html#try/control-profiles). The second row uses `slot` 2 in the proposed API. Only the owner picks the profiles. A requested follow-up is kept as an unsent draft, with existing drafts preserved.
- [Try the app actions API](../../../dist-prototype/togle-astra-design.html#try/control-api) and download the proposed JSON contract. The offline example accepts six action types for setup, Today counts, a task, a room, a [reply draft](../../../dist-prototype/togle-astra-design.html#try/control-draft) and navigation. Describe, request, status, cancel and events are caller operations. There is no approval operation for an agent. [Change callers or stop access](../../../dist-prototype/togle-astra-design.html#try/control-limits).
- The UI, Geni and outside assistants share the relevant local actions. Buttons have names, the account and computer are visible, and missing information has a control to resolve it. A real host must bind identity and enforce scope outside caller-supplied JSON. A button on an agent-controlled screen cannot prove the person accepted a sensitive request. Native implementation must isolate those steps, reconcile provider returns, persist per-action outcomes and handle interrupted launches. This HTML simulates them in memory. It creates no MCP or network endpoint and does not run a CLI.
- [Recover an unread message](../../../dist-prototype/togle-astra-design.html#try/terminal-stalled) shows an idle CLI whose prompt is uncertain. The queue exposes the reason without copying terminal text. After a simulated receiving client reports a clear editor and checks its messages, the originals are handled in order. A user draft, a decision prompt or a pause keeps automatic delivery on hold. An older host that cannot report the cause must leave it unspecified.

## One terminal on two devices

[Paired archives](../../../dist-prototype/togle-astra-design.html#try/terminal-archive) uses the owning computer’s flags to keep eight archived sessions apart from four current ones. [Independent text size](../../../dist-prototype/togle-astra-design.html#try/terminal-shared-size) shows one Antigravity session on two screens. Change the desktop text size, scroll the narrower screen and check that the unsent draft stays local. The browser simulates the shared output. A real terminal also needs tests of which viewer can change the program’s row and column count, including when the other viewer uses an older build.

## Product roadmap

Open the [roadmap in Astra](../../../dist-prototype/togle-astra-design.html#research/roadmap) or [play the customer update](../../../dist-prototype/togle-astra-design.html#try/roadmap-promise). The example starts with a failed staging check and a promised reply. One laptop has two installed agents, a connected Work mailbox and a private standup brief that already includes the release task. The sample uses Free. The goal is to finish the work without explaining it again at each step.

1. Choose **Plan a fix** and review the two profiles before starting. Claude Code prepares a local fix and Codex reviews it. Each report identifies its task, profile, project, branch and revision. The earlier result stays available separately.
2. Open the upcoming standup. The private brief uses the selected task and shows the current staging result. Maya’s customer call is her deadline. It does not create a calendar event. A phone only sees a deliberately shared excerpt.
3. Return to Today. Review the current build and the proposed reply. A successful staging check leaves production unconfirmed. Try [an earlier build](../../../dist-prototype/togle-astra-design.html#try/follow-revision) and [an offline computer](../../../dist-prototype/togle-astra-design.html#try/follow-deadline).

Use three requests from Leo to check how the design handles evidence. The [Tokyo email](../../../dist-prototype/togle-astra-design.html#try/roadmap-local) can use the local report at 9:08 AM. The [meeting action](../../../dist-prototype/togle-astra-design.html#try/roadmap-meeting) asks for a New York staging check on the release. It can use the email thread to reach Leo. [WEB-218](../../../dist-prototype/togle-astra-design.html#try/roadmap-issue) needs a separate Android check. Change the request after drafting to see the original evidence preserved and posting blocked. The sample covers these specific questions. A real integration would need stable source versions and verifiable observations.

The [first launch example](../../../dist-prototype/togle-astra-design.html#try/roadmap-recent) starts with a shell and no scheduled jobs. **Open recent work** previews a saved conversation and one running in a separate window. Only the saved conversation can continue in this example. The native [outside-session controls](../../../native/terminal/src/chat/outside.rs) have additional cases, including an explicit takeover. Actual resume depends on the host verifying the conversation, folder and provider ownership. [Session formats](../../session-formats.md) describes platform limits.

The [interrupted task](../../../dist-prototype/togle-astra-design.html#try/roadmap-next) can resume at a sample reset or continue with a reviewed patch. The [second computer](../../../dist-prototype/togle-astra-design.html#try/roadmap-move) must have a matching checkout. Try a collision and an uncertain receipt. [Take it back](../../../dist-prototype/togle-astra-design.html#try/roadmap-takeback) releases the original and shows any late patch separately. The prototype models file fingerprints, late delivery and a missed reset. A native host would need to recheck files at acceptance and completion, including changes made outside Togle. The native [goal workflow](../../geni.md#let-two-agents-work-on-a-goal) already starts a writer and a reviewer. A real handoff still needs a durable record of ownership, provider support, a clean target and recovery tests at every step of the transfer. The screen comparisons are illustrative renders. The prototype runs no emulator.

The [roadmap](../../../dist-prototype/togle-astra-design.html#research/roadmap) also links to the session view switch, quick questions, private excerpts, sample scripting, provider sign-in, device discovery and active update versions. These examples use in-memory state. The wake signal in [Agent messages](../../../dist-prototype/togle-astra-design.html#try/terminal-incoming) changes no receipt. A real adapter needs evidence that an empty prompt is safe. [Claude Code documents an idle hook](https://code.claude.com/docs/en/hooks) that needs testing with the installed version. An approval, draft, unclear prompt or unsupported CLI must hold the signal.

### Shared project instructions

Try [Project instructions](../../../dist-prototype/togle-astra-design.html#try/roadmap-rules). [T3’s own Claude file](https://github.com/pingdotgg/t3code/blob/main/CLAUDE.md) imports its repository’s AGENTS.md. The [T3 discussion of global rules](https://github.com/pingdotgg/t3code/discussions/52313) describes provider-specific handling. Neither demonstrates a universal file loader. Keep project files in their own working tree, use the native CLI’s instruction mechanism and show the expected path for each profile. An optional reviewed import preserves existing Claude notes. Never append a second copy of the file to each prompt.

| Provider | Checks before launch |
| --- | --- |
| [Codex](https://developers.openai.com/codex/guides/agents-md/) | Use that profile’s home and working directory. Check the repository root through the current folder, overrides, fallback names and the cumulative byte limit. The default is 32 KiB. |
| [Claude Code](https://code.claude.com/docs/en/memory) | Direct AGENTS.md support starts in 2.1.277 and depends on settings and existing Claude files in the folder and its ancestors. Check imports before proposing a change. A matching [InstructionsLoaded event](https://code.claude.com/docs/en/hooks) provides evidence of loading. Direct AGENTS.md reads can emit it from 2.1.346. |
| [Antigravity](https://antigravity.google/docs/rules/?tab=cli) and [Grok Build](https://x.ai/build) | Check the exact CLI release, workspace roots and competing rules before reporting effective instructions. A configured custom command or similar display name alone gives insufficient evidence. |

The sample models selected files, size limits, reported events and an outside edit. The host would need to inspect real paths and recheck the profile, file identity and current contents at launch. Compare approved versions when switching machines. A different checkout may have different instructions. Instructions do not confer access. Treat edits by tools or agents as unreviewed changes.

### Commercial test

Start with freelancers and small agencies that personally answer to clients. [T3 already offers remote access](https://t3.codes/docs/remote-access) and [delegation](https://t3.codes/docs/subagents). [Duet follows up on promises](https://claude.com/product/claude-duet) and [dots can coordinate Codex work and help in meetings](https://help.openai.com/en/articles/20001530-getting-started-with-your-dot). An existing customer of all three has little reason to add a fourth subscription solely for the overlapping features.

Use [two repositories with no company inbox](../../../dist-prototype/togle-astra-design.html#try/roadmap-builds). Ask whether the developer can identify a stale check, get independent evidence and return an accurate answer in the app they already use. A second test [compares two offline outcomes](../../../dist-prototype/togle-astra-design.html#try/roadmap-away) with the same reminder. The current [relay sender](../../../native/reach/src/relay.rs) sets keep to false. Retaining a later report is a simulation and a pricing hypothesis. No hosting, encryption, notification, billing or retention behavior is implemented by this page. Keep phone pricing and the existing plan unchanged during research.

See [the proposed pilot](../../../dist-prototype/togle-astra-design.html#cases/decisions-buyer) for the recruitment, repeat-use and payment criteria. The numbers are proposed decision thresholds for a small exploratory trial. No customer interviews, payments or renewals are implied.

## Open an account agent

In [Personal Email](../../../dist-prototype/togle-astra-design.html#try/tools-codex-email), choose **Open terminal** on the warning, empty view or assistant answer. Type `/mcp`, go **Back** and open the agent from another entry point. The same command history is still there. The agent stays out of project Sessions, including when the person is inspecting it. Open the healthy agent from its direct conversation or **Check status**.

The owning computer keeps one agent for each area, account and assigned profile and folder. Tools assigned to the same Inbox agent share its history. Calendar, different accounts and separately assigned tools keep their own histories. Opening a view sends no command and runs no check. The host should attach to the live process or resume the verified conversation, serialize checks and wait when someone is typing or a prompt needs attention. Missing history and older hosts need an explanation instead of a silent fallback to a general session.

The sample Codex profile has two Gmail links. The agent can inspect check results without receiving direct access to the whole Gmail app. Its own `/mcp` output does not establish whether Togle can read mail. **Check connection** inspects the configured read path. **Choose mailbox** offers both without preselecting either. Choose one in Inbox or the terminal, then **Retry** to verify and remember it for this source. Only alex.m@example.net has sample messages. Check the other link to see an empty inbox. New checks must use only the chosen link and allowed read tools. If that link disappears the agent must stop and ask for a new selection. The phone never receives the mailbox chooser or private terminal history.

The standalone preview uses sample commands, messages and links. It never launches a CLI, authenticates or reads a real mailbox.

Also try [expired sign-in](../../../dist-prototype/togle-astra-design.html#try/tools-email-terminal), [working mail alongside a failed connection](../../../dist-prototype/togle-astra-design.html#try/tools-partial-terminal) and [Calendar](../../../dist-prototype/togle-astra-design.html#try/tools-calendar-terminal). A phone with feed access can inspect shared connections. Setup stays on the owning desktop. Changing a connection invalidates the old recovery action.

## Review product behavior

Open [Cases](../../../dist-prototype/togle-astra-design.html#cases) to look up a workflow, permission, failure or unresolved question. [Decisions](../../../dist-prototype/togle-astra-design.html#cases/rules) groups the rules with their rationale and sources. Each case describes the starting conditions, steps, expected behavior and recovery. Search by title, code, source, device, review note or keyword. Filter by area, case type or review status.

1. Start with [following a room conversation](../../../dist-prototype/togle-astra-design.html#cases/room-shared). Choose **Try case** to open an independent sample workspace. The prompt expands to show the complete case. Step arrows change the instructions. Use the actual controls to perform the actions.
2. Switch between Desktop, Both and Phone. In Both on a narrow screen, swipe between devices. **Restart** restores that case’s original data and appearance. **Back to cases** returns to the review. The original Design workspace stays mounted, including any timers already running there.
3. Mark a case **Reviewed** or **Needs work** and write a note. **Save HTML** downloads an interactive review copy. Open it to resume with the same notes and marks. **Export Markdown** produces a readable report. Both include the complete catalog and all review notes. Neither includes live preview state, example workspace drafts or local preferences. Edits since the last download are lost on reload. Use sample data and review notes suitable for anyone who will receive the file.
4. Use `#cases/<id>` to open a case record and `#try/<id>` to start a playable case directly. The descriptive IDs remain stable when the catalog is reordered. With JavaScript disabled, open the HTML to read the same rules and expandable case records, including any saved notes.

| Label in Decisions | How to interpret it |
| --- | --- |
| Product direction | A requested product choice, such as a CLI for everyday Geni and a connected AI account for live assistance. |
| Build rule | Behavior specified by the cited native guide or implementation. The case runs against sample data. |
| Astra proposal | A proposed interaction or product behavior that may need implementation or approval. |
| Build reference | A native constraint, failure boundary or separate test that the preview helps explain. |
| Pending decision | An unresolved question. A review mark records the reviewer’s assessment and never changes the product rule. |

Review [open questions](../../../dist-prototype/togle-astra-design.html#cases/rules) under **Pending decision**. They cover pricing, release readiness, consent and retention, delivery evidence, native terminal input, billing interruptions, self-managed connections, performance and mobile access. Each decision links back to its relevant examples. Use `#cases/rules/<id>` for a direct decision link. The [native comparison](../../../dist-prototype/togle-astra-design.html#cases/platform-parity) records where the current Geni guide differs from the requested design. Calendar writes in the design assume a separate write-capable integration. Native agent calendars currently provide read-only reports.

## Free and Pro

Open [Compare plans](../../../dist-prototype/togle-astra-design.html#plans) or **Settings → Account & plan**. The single-computer workspace starts on Free, signed out. The paired and live assistance examples use sample Pro accounts. Joining the waitlist keeps Free. **Preview Pro** simulates membership separately. No email, payment, cloud storage or provider request leaves the file.

| Try this | What to verify |
| --- | --- |
| [Local scheduling](../../../dist-prototype/togle-astra-design.html#try/plans-guest) | An awake computer can run a scheduled job without Togle sign-in. Provider permissions still apply. |
| [Free follow-up](../../../dist-prototype/togle-astra-design.html#try/plans-request) | Ask “Keep checking while my laptop is closed”. Keep editing or review a local check on an awake computer. |
| [Local release evidence](../../../dist-prototype/togle-astra-design.html#try/plans-monitor) | Use the existing agent on Free. Check staging, production and missing evidence for the specific release revision. No background server is needed. |
| [Free notes](../../../dist-prototype/togle-astra-design.html#try/plans-notes) and [private answers](../../../dist-prototype/togle-astra-design.html#try/plans-live) | Finish a meeting with notes or opt into Pro live support with a separate AI connection. Review consent and choose whether to include project evidence. |
| [Recovery](../../../dist-prototype/togle-astra-design.html#try/plans-restore) | The sync example covers scheduled report history only. Restore missing reports without replacing existing records. |
| [Cancellation](../../../dist-prototype/togle-astra-design.html#try/plans-cancel) and [outage](../../../dist-prototype/togle-astra-design.html#try/plans-outage) | Turn off renewal, undo it or simulate period end. A service interruption leaves membership intact. Keep local data, approvals and jobs. |

The proposed $8 USD monthly price covers one person. There is no device-count trigger, annual offer or included AI usage. Private live help, Studio, managed remote access and optional scheduled report sync are Pro features in this design. Togle-hosted monitoring is on hold. Current release availability and production enforcement are separate.

## Validate a change

After building the file, run the optional browser checks from this directory with Playwright and Chromium available. If Playwright is installed elsewhere, set `PLAYWRIGHT_MODULE` to the file URL of its `index.mjs` module. The default engine is Chromium. Set `PLAYWRIGHT_BROWSER` to `firefox` or `webkit` to check another installed engine.

```sh
node check-browser.mjs reader journeys 1440 1024 390 320
node check-browser.mjs try/notices-command try/boundaries-usage
node check-browser.mjs try/room-shared try/room-direct try/room-handoff try/room-approval try/room-phone
```

`reader` checks the offline archive, decision filters, restart, workspace isolation, review downloads and reopening a saved copy. `journeys` exercises representative interactions through the visible controls. Each width opens every playable case, checking the expected devices, rendering, dialog fit and browser errors. Opening a case alone does not verify each subsequent action.

To add a rule or case, edit its `cases-*.js` area. Keep the case ID stable, add any starting fixture to `case-seeds.js` and drive actions through the regular workspace. Add model assertions and review the path at desktop and phone sizes. The catalog in `cases.js` supplies the interactive reader, the no-script archive and both exports.

## Try the design

The desktop starts with **One computer**. Open [Devices](../../../dist-prototype/togle-astra-design.html#devices) and choose **Manage → Rename**. Use **Add device** to name another computer or pair a phone. Phone access starts off for every computer. The preview supports one phone at a time. Changing the scenario or reloading resets the sample devices.

Choose **Paired devices** in the preview controls or open [Both](../../../dist-prototype/togle-astra-design.html#both) to try a connected example. Phone previews and cross-device cases can start with sample devices already paired.

Choose **Manage Tasks** to work with Geni across the current task list. **Open agent** on a task takes you to its terminal. Each tab has its own selection, search and Geni draft. Choose **New task** for a to-do or include a time to schedule work.

| View | What belongs here | What Geni does |
| --- | --- | --- |
| [All](../../../dist-prototype/togle-astra-design.html#tasks) | Open and completed tasks, including accepted suggestions and follow-ups. | Highlights work that needs your input. You decide when to delegate. |
| [Suggested](../../../dist-prototype/togle-astra-design.html#suggested) | Ideas from messages and meetings you can access. | Explains the source. **Add to Tasks** creates one to-do in All. **Dismiss** hides the idea, with Undo. Neither action starts work or sends a reply. |
| [Scheduled](../../../dist-prototype/togle-astra-design.html#scheduled) | Active, paused and completed schedules, including account routines. | Shows the next runs and keeps reports here. **Add follow-up** creates one linked to-do per ready report. Skipped runs stay in history. |

In [Ask Geni](../../../dist-prototype/togle-astra-design.html#checks), say **Work through my to-dos**. The preview starts up to 12 eligible Work tasks on the selected computer, one at a time. Each result triggers the next task, even after closing the sidebar. Say **Stop after this task** to leave the rest untouched. A request covers the tasks present when it was sent. Personal tasks require an explicit request and phone-only notes stay private.

Use **New task**, [Scheduled](../../../dist-prototype/togle-astra-design.html#scheduled) or **Ask Geni** to enter **Review builds every weekday at 9 AM**. Geni resolves the agent and project. The Scheduled list lets you pause, edit or remove work. The preview recognizes example requests in English with a time at the start or end, including tomorrow, daily, weekdays, weekly day names and time in minutes or hours. Its clock starts at 9:15 AM in Berlin on September 15, 2026. While the HTML stays open, each elapsed minute advances the sample clock. Due tasks produce simulated reports. No external agent or operating system scheduler runs.

**Design** opens Today. The walkthrough above the workspace explains each change and suggests one action. **Cases** opens the product review. **Research** opens a separate page with the design rationale, references, linked experiments and proposed usability tests. Returning to Design keeps the current state. Choosing an experiment in Research starts fresh.

| Fragment | What to try |
| --- | --- |
| [#try/notices-read](../../../dist-prototype/togle-astra-design.html#try/notices-read) | In normal Geni open **Decisions** on one screen and compare the other. Seeing a question and resolving it are separate. Use **Activity** to open running work and scheduled jobs. |
| [#try/status-manage](../../../dist-prototype/togle-astra-design.html#try/status-manage) | Choose **Work Email → Manage with Geni**. Edit the question. Check once or separately approve recurring reads. Inspect the schedule in Tasks. |
| [#try/commands-race](../../../dist-prototype/togle-astra-design.html#try/commands-race) | Open the same command on both devices and resolve it once. Compare a one-time decision with [session YOLO](../../../dist-prototype/togle-astra-design.html#try/yolo-revoke). |
| [#try/tasks-quote](../../../dist-prototype/togle-astra-design.html#try/tasks-quote) | Quote an agent reply. Check that only a sent excerpt appears on the other screen and the draft stays local. |
| [Automatic tasks](../../../dist-prototype/togle-astra-design.html#try/checks-queue) | Ask Geni to work through your to-dos, close the sidebar and watch Tasks update. |
| [One-time task](../../../dist-prototype/togle-astra-design.html#try/jobs-once) | Send “Check staging in 1 minute”. Inspect the result in Run history. |
| [#try/devices-add](../../../dist-prototype/togle-astra-design.html#try/devices-add) | Add a computer, start a session there and rename the computer. The session and draft stay in place. |
| [#try/devices-phone](../../../dist-prototype/togle-astra-design.html#try/devices-phone) | Pair a phone and choose which tasks and sessions to share. |
| [#try/jobs-phone](../../../dist-prototype/togle-astra-design.html#try/jobs-phone) | Schedule a job on Remote PC from a phone using Geni on My computer. Check the time zone and confirm the instructions stay off the shared list. |
| [#try/devices-mismatch](../../../dist-prototype/togle-astra-design.html#try/devices-mismatch) | Reject a mismatched device and then approve a new invitation. The newly paired phone starts with no shared work. |
| [#try/studio-setup](../../../dist-prototype/togle-astra-design.html#try/studio-setup) | Simulate connecting Studio, choose the single **Togle Microphone** and disconnect. [Try dictation](../../../dist-prototype/togle-astra-design.html#try/preferences-insert) using sample text. |
| [#try/studio-meeting](../../../dist-prototype/togle-astra-design.html#try/studio-meeting) | After opting in to Studio for meetings, start the sample call. Disconnect Studio. The call pauses until you reconnect and explicitly resume. Compare [an unavailable input at startup](../../../dist-prototype/togle-astra-design.html#try/studio-blocked). |
| #start or #setup | Type `pwd` before setup. Ask Geni a question, try a goal or choose **Connect Inbox and Calendar**. Check the account and choose **Connect selected tools**. Expand **Connection settings** to pick the CLI and computer. Or skip setup and keep using the shell. |
| [#rooms](../../../dist-prototype/togle-astra-design.html#rooms) | Read the conversation in **#release** or switch to **#website** to see the same agent in another role. |
| [#try/room-start](../../../dist-prototype/togle-astra-design.html#try/room-start) | Create a new room with existing agents. |
| [#try/room-invite](../../../dist-prototype/togle-astra-design.html#try/room-invite) | Start an agent in a room. Give it a project, CLI profile and role. |
| [#try/room-mention](../../../dist-prototype/togle-astra-design.html#try/room-mention) | Type **@** or use the **@** button and choose a member. The name stays in the message. |
| [#try/room-join](../../../dist-prototype/togle-astra-design.html#try/room-join) | Add a running agent to a room and reopen its original task and terminal. |
| [#history](../../../dist-prototype/togle-astra-design.html#history) | Browse saved conversations in **Ask Geni → History**. Live meeting history stays on desktop. |
| [#try/routing-manage-inbox](../../../dist-prototype/togle-astra-design.html#try/routing-manage-inbox) | Filter Inbox to Work and choose **Manage Inbox**. Open the Work agent’s controls, then ask Inbox Geni about both accounts. |
| [#try/routing-manage-calendar](../../../dist-prototype/togle-astra-design.html#try/routing-manage-calendar) | Choose **Manage Calendar** in Week or Agenda. Check Personal appointments and plan the whole day. [Try both buttons on a phone](../../../dist-prototype/togle-astra-design.html#try/routing-manage-phone). |
| [#try/routing-inbox](../../../dist-prototype/togle-astra-design.html#try/routing-inbox) | Ask about both accounts. Read another email, open its thread, then return to the unsent Inbox question. |
| [#try/routing-calendar](../../../dist-prototype/togle-astra-design.html#try/routing-calendar) | Plan the day across accounts and prepare one event. [Try a disconnected account](../../../dist-prototype/togle-astra-design.html#try/routing-partial). |
| [#try/routing-direct-inbox](../../../dist-prototype/togle-astra-design.html#try/routing-direct-inbox) | Open the account picker in the Geni panel, talk to Work directly and return to the coordinator. [Try a Calendar agent](../../../dist-prototype/togle-astra-design.html#try/routing-direct-calendar). |
| [#try/routing-direct-control](../../../dist-prototype/togle-astra-design.html#try/routing-direct-control) | Request a pause, review one source, then resume its checks. [Try changing its assigned agent](../../../dist-prototype/togle-astra-design.html#try/routing-direct-change). |
| [#live-setup](../../../dist-prototype/togle-astra-design.html#live-setup) | Normal chat and meeting prep work before you connect a sample AI account. Start live support on desktop, ask privately and finish the call. Compare **Private session** with the phone recap. |
| #today | Ask Geni what needs attention, choose **Plan a goal** or **Watch checks** on Maya’s request. The watched item moves below urgent questions and returns when the staging result is ready. |
| #goal | Review the proposed Storefront goal. Use the proposed roles or open **Customize plan** to choose an implementer and a reviewer. **Unlink** makes it a standalone goal with an editable project, account and computer. |
| #failed | Choose **Plan a fix** and **Start plan**. Inspect the implementation and review sessions in **View plan**. After the staging recheck, review the reply and open its supporting terminal. |
| #tasks | Choose **Open agent** on **Fix dates in CSV exports** to open Storefront. Use **Open task** to return. |
| #inbox | Filter by Slack or Jira and review a reply in its original thread or issue. Return to All sources and open “Can we ship on Friday?” Choose **When checks pass** and **Watch checks**. The last simulated release check finishes in about seven seconds. Review the new draft and its sending account. Nothing sends automatically. |
| #calendar | Switch between **Agenda** and **Week**, visit Tasks and come back. Each preview device remembers its choice. In Week choose **Find a time**. Compare the suggested slots, change the duration and review guests before sending a simulated invitation. |
| #meetings | Include a task in a meeting brief. Start notes on desktop and finish with a linked follow-up. |
| #live | On desktop, finish the sample standup. Choose **Link to Friday release** to add a follow-up checkbox to the existing task, or **Add to Tasks** for a separate task. The phone can read the finished recap in Calendar. |
| #settings | Search for a microphone, change the default agent profile or adjust phone access. The gear in Ask Geni opens its own section. |
| #terminal | Start a shell in storefront, run `pwd`, then use **Link task**. Choose an existing task and a master profile. Try a split or run `npm run dev` on the same port twice. |
| #devices | Rename the computer or choose **Add device**. See which sessions, tools and scheduled tasks depend on each computer. |
| #both | Answer a question on the phone. Check the count on both screens. Type in Storefront from either permitted screen. Ask Geni on My computer and open the same conversation on the phone. |
| #phone | Try the same flows using the phone alone. Use the terminal icon in Today or Tasks for sessions. Ask Geni is in the header. Preview options contains the guided prompts and layout controls on a small screen. |
| #missing or #expired | Open Storefront launch review. Repair only the Work calendar agent’s MCP connection in Claude Code. |
| #offline | Reconnect Remote PC from Devices and return to the original release session. |
| #research | Review the evidence, open the linked examples and inspect the usability test plan. |
| #research/roadmap | Compare T3 Code, Claude Duet and ChatGPT dots. Try a customer update from Inbox to agent review, meeting prep and an approved reply. |

## Try a goal across two devices

Open the [paired example](../../../dist-prototype/togle-astra-design.html#both) and enter “Have Claude Code fix the CSV export, have Codex review it, then draft Maya an update” in Today. The proposed plan names each agent and the project. Expand **Agent instructions** to review or edit each message separately. **Start plan** creates a simulated task and terminal for the first agent. Pause from the phone, inspect the session on desktop and resume. The second agent gets its own task after the first finishes. Changes to permissions, profiles, connectivity or task links can pause the handoff. No step sends email or publishes code.

For a goal without inbox or calendar access, open **First launch** and choose **Try a two-agent goal**. The original shell stays available. A standalone goal ends with **Review result** and **Mark goal done**.

To test a changed result, open **Inbox**, choose **Use draft** on Maya’s Friday email and add a personal note. Choose **When checks pass**, then **Watch checks** and **Review reply**. After the last check finishes, close and reopen review. Sending stays disabled until you compare the current result and explicitly choose your wording. Refreshing an unchanged generated paragraph keeps the rest of the draft. If the paragraph itself changed, preview the replacement or return to your own text.

## Workspace controls

The desktop title bar keeps **Jump to** and **Ask Geni** immediately beside the Windows controls. Double-click the bar or use Maximize to hide the walkthrough and Restore down to bring it back. Minimize and Close only hide the simulated workspace. Restore or reopen it to continue with your draft.

Drag the right edge of the desktop sidebar to resize it. Drag left to show just the icons and right to bring the labels back. Double-click the divider to reset the width. You can also focus the divider with Tab and use the arrow keys. The preview remembers your width on this computer.

[Resize the task list](../../../dist-prototype/togle-astra-design.html#try/tasks-resize) by dragging the divider beside the selected task. All, Suggested and Scheduled share the same width. With the divider focused, use Left and Right for 16-pixel steps, Home and End for the limits, or Enter to reset. Double-click also resets it. Design remembers this width separately from the sidebar and fits it to the available space when Geni opens. Phones and narrow windows keep a full-width list and detail view.

The session tree goes from computer to folder to group. Arrow keys navigate the tree. New session offers your recent folders and an option to choose another path. A folder appears in the tree while it has sessions. Expand setup if you want to change the agent profile. Press Enter to accept the suggested title. Each opens a single tab. Use the plus beside Sessions for a different project. Phones keep Today, Tasks, Inbox, Calendar and Rooms in the bottom bar and open sessions from Today or Tasks.

A **standalone group** can start with a shell or an agent. Its tabs appear in the main panel. **Link task** selects a task on the same computer and account or creates a new one. The running agent becomes the master. If there is only a shell, choose a profile and a new master opens first. The task’s requests and replies go to that agent. Unlink after stopping or completing active work. The conversation stays with the task, and all tabs, history and drafts stay in the group. Devices with input permission can type directly and keep independent drafts.

## When Geni should interrupt

Start with the outcome. Goals, connections and tasks show a short review with the destination and scope. Geni suggests profiles, folders and roles. Open the details to change them. For a new task, a time in the request takes precedence over starting immediately.

- [Capture a named task](../../../dist-prototype/togle-astra-design.html#try/requests-title) from Today. Cancel keeps the request available. A search or a phone-only filter prevents an accidental batch of hidden work.
- [Prepare the next meeting](../../../dist-prototype/togle-astra-design.html#try/requests-next) using one authorized event. Ask the user to choose when coverage is incomplete or start times tie. Reading the calendar never starts audio.
- [Draft a reply](../../../dist-prototype/togle-astra-design.html#try/requests-recipient) directly when there is one matching conversation. Offer matching threads if there are several. Drafting, applying and sending remain separate actions.
- Use **Decisions** for questions, reviews and exceptions like a skipped run. Successful reports and optional meeting preparation stay in **Activity**. Resolve the underlying item to clear the decision.

## Agent messages in a terminal

In [the terminal](../../../dist-prototype/togle-astra-design.html#try/terminal-project), type **%** to search connected computers for agents, project folders or CLI profiles. Filter the results, use the arrow keys and press Tab or Enter to insert a name. Escape keeps the literal text. Pick **Reviewer**, **togle** and **CodexRoman** to reuse an agent and start one new session in the same prompt. Review the destination shown below the text. No message is sent by selecting a result.

- [Editing](../../../dist-prototype/togle-astra-design.html#try/terminal-edit) supports ordinary selection, replacement, Backspace, Delete, multiline input and a separate draft per device. A plain shell keeps its normal percent signs. Pasted addresses, terminal history and agent output carry no permission.
- [Delegate work](../../../dist-prototype/togle-astra-design.html#try/terminal-talk) to any ordinary session in the workspace, including another project on a trusted computer. A unique name works directly. **%** resolves ambiguity. Agents act on assignments with their existing instructions and tools. There is no pairing step between agents, separate permission to speak, or fixed turn cap. The recipient never acquires the sender’s data, terminal permissions or approvals.
- [Busy agents](../../../dist-prototype/togle-astra-design.html#try/terminal-busy) finish their current turn. [Two agents writing together](../../../dist-prototype/togle-astra-design.html#try/terminal-race) leave a human draft in place. The host gives submitted user input priority over waiting agent messages and handles one request per destination at a time. Other sessions can work independently.
- [Recovery](../../../dist-prototype/togle-astra-design.html#try/terminal-recovery) preserves the original message and its identity beyond scrollback. The sender must save the body and ID before acknowledging acceptance. The destination checks for prior receipts before delivery. A missing receipt after a possible CLI action leaves a visible unresolved message. A reconnect can recover a saved answer without invoking the CLI again.
- This standalone page simulates persistence in memory. Its **Restart sample host** control restores sample message and receipt records. Reloading the page resets example data. For a [missing receipt after an interruption](../../../dist-prototype/togle-astra-design.html#try/terminal-unconfirmed), open the original session before confirming or deliberately repeating the request. Native testing must cover disk errors before acceptance, process loss on both sides of a write, repeated delivery, stalled sessions and untrusted CLI prompts.

## Checking feasibility before designing a workflow

For each new behavior, trace the current implementation, check the supported interface for each client and run an isolated test where possible. Record the version, what was observed, where it stops working and what a person sees there. Separate a product decision from a proposed interaction and a verified build capability. A scripted result is evidence about the interaction only.

### Provider accounts · 28 December 2026

The [account setup design](../../../dist-prototype/togle-astra-design.html#try/control-login) leaves authentication to the unmodified provider program. The proposed app API reports status without passing login codes or tokens. [Anthropic’s conditions for hosting Claude Code](https://code.claude.com/docs/en/legal-and-compliance) distinguish direct use of Claude Code from providing an independent agent service. [The Agent SDK policy](https://code.claude.com/docs/en/agent-sdk/overview) requires prior approval to offer subscription login or subscription limits in third-party products. Validate provider terms before release. API billing is a separate choice.

### Agent messages · 28 December 2026

[Try an idle session](../../../dist-prototype/togle-astra-design.html#try/terminal-incoming) or [read the evidence](../../../dist-prototype/togle-astra-design.html#cases/terminal-feasibility). The proposed channel belongs to the existing session. It works across projects on trusted computers. Each agent can carry out work with its own tools. Progress sharing is separate. It needs no extra room, account or agent. The person continues to type into the native CLI. The host stores each agent request with its sender, destination and stable ID. Agent messages shows only that session’s exchanges. A reply references its request. A room keeps its separate audience.

| Interface | Evidence | Design consequence |
|---|---|---|
| Togle build 473231cc70 | [The previous host](https://github.com/togle-app/togle/blob/473231cc70/native/host/src/server/geni_sessions/partners.rs) could type agent requests into the CLI with a sender header. A tool call could claim an unread item first. | A request that appeared in chat could still have an uncertain receipt. Check the original ID before retrying. |
| Windows Dev c07b42e4 | The [updated host](https://github.com/togle-app/togle/blob/c07b42e4/native/host/src/server/geni_sessions/partners.rs) and [message tools](https://github.com/togle-app/togle/blob/c07b42e4/native/host/src/togle/mcp.rs) use a separate mailbox. The packaged host passed isolated tests with simulated Claude Code and Codex sessions in different folders. | The tool can collect several messages together. The interactive example takes them one at a time. A fixed reminder can appear at an empty prompt. A verified reply can settle an uncertain receipt without replaying the request. |
| Windows Dev eefef2c5 | A read request was still available after 299 other messages. At 300, the [recent history limit](https://github.com/togle-app/togle/blob/eefef2c5/native/host/src/geni/collab.rs#L600-L635) removed its reply address. An unread request survived 320 other messages. | [Try a late reply](../../../dist-prototype/togle-astra-design.html#try/terminal-late-reply). The sample keeps the address without the original text. Check the exact request ID, both sessions and device membership again before accepting an answer. |
| Codex CLI 0.180.0 | With a disposable profile, an ephemeral thread and a local dummy provider, [thread/inject_items](https://developers.openai.com/codex/app-server/) accepted sample context, stayed idle and made zero provider requests. A turn/start control began one turn and emitted a userMessage. The local wake_on_agent_messages feature was off and under development. | A normal prompt would mix the two authors. Keep requests waiting until the agent checks. A context append alone cannot promise a reply. |
| Claude Code | [Channel reference](https://code.claude.com/docs/en/channels-reference) describes a preview event route, a one-line native summary and plugin restrictions. Busy sessions may receive grouped events. Local CLI version was 2.1.358. A live Togle channel was not tested. | Verify eligibility for this session before promising automatic wake. An event may signal pending work. Only a successful check can claim a message. |
| Other profiles | There is no verified common wake interface. | Keep ordinary terminals usable. Do not silently submit agent text as a user prompt. |

**Acceptance checks** include an idle CLI, a working CLI, a draft on either device, command approval, password entry, revoked access, two concurrent senders, offline recovery and a late answer. A notification may cover several IDs, but each message keeps its own receipt. Opening the panel does not claim a message. The CLI can display its own tool activity. The example control **Simulate agent check** represents the recipient calling a tool. A direct check sends no keystrokes and can preserve an open draft. An idle wake can use a fixed check request only at a reliably empty input line. A reply to the original ID from its authenticated recipient settles an uncertain receipt. Agent text is never pasted into the prompt.

**[Update ready](../../../dist-prototype/togle-astra-design.html#cases/terminal-update)** can remain visible after the desktop restarts. The Windows test preserved live terminals on the previous host and activated the staged host after the last test shell closed. Start fresh supported sessions after activation. The paired-host tests used simulated devices. The test results do not establish how every installed provider handles an idle reminder.

### Profiles on paired computers · 28 December 2026

[Compare two profiles named Roman](../../../dist-prototype/togle-astra-design.html#try/terminal-profiles) by typing **%roman**. One sample Codex account is available on two computers. Its address also appears on a Claude Code profile. The desktop owner sees the addresses allowed for display. The phone uses the computer, profile nickname and CLI. This visibility rule is a proposal.

- **Choosing where to run.** The [native profile](../../../native/session/src/lib.rs) has a provider, a local ID and a nickname. The [host checks a launch offer](../../../native/host/src/server/task_launch.rs) in the selected project's scope. In the design, keep the paired computer, provider, local profile and current offer together. Recheck access, pairing and the account binding before launch. If the host detects a changed binding, keep the draft and ask for a new selection. An existing conversation stays attached to its host and session ID.
- **Recognizing a login.** Togle already [reads account information for usage reports](../../../native/host/src/usage/accounts.rs) for some Codex and Claude Code logins. Group only when the same provider supplies enough evidence of a shared account and workspace. An email helps a person recognize a profile. It can occur on several computers and in several organizations. Neither the email nor a usage match gives an agent access. Keep these labels out of the submitted prompt.
- **Limits of the evidence.** [Codex account/read](https://developers.openai.com/codex/app-server/) and the local 0.180.0 schema allow a missing email. The local [Claude Code status](https://code.claude.com/docs/en/cli-reference) on 2.1.358 reported email and organization ID. [Antigravity](https://antigravity.google/docs/install/) and [Grok Build](https://docs.grok.com/build/overview) also support API keys. A stable, machine-readable account and workspace identity for every login mode on those CLIs remains unverified. Keep unknown profiles separate. An exact launch destination is still possible even if the provider account is unknown.
- **Before implementation.** Check two workspaces with the same address, two profiles with different instructions on one computer, an account change after selection and a re-paired computer with the old name. The sample simulates the host changing its offer. Test real invalidation for each CLI before promising account change detection.

## Promises and evidence

[Send an interim reply](../../../dist-prototype/togle-astra-design.html#try/follow-progress) to keep the follow-up in Today. Compare the [deadline while offline](../../../dist-prototype/togle-astra-design.html#try/follow-deadline) with [a changed build](../../../dist-prototype/togle-astra-design.html#try/follow-revision). The promised reply, scheduled reminder and local check are separate choices. [Inspect the change](../../../dist-prototype/togle-astra-design.html#try/follow-changes) and compare local tests with staging and production. Each result names its source. No message leaves this file.

For email, [switch the mailbox](../../../dist-prototype/togle-astra-design.html#try/tools-mailbox-switch) and verify it before replacing an existing connection. [Earlier questions](../../../dist-prototype/togle-astra-design.html#try/tools-previous) stay on the original computer with the original agent.

## Rooms

A room is shared chat history for you and the agents you invite. The room has no terminal or CLI of its own. An agent can belong to multiple rooms and have a different role in each. Roles guide replies without changing permissions, tasks, private transcripts or access to another terminal.

- Open [Rooms](../../../dist-prototype/togle-astra-design.html#try/room-shared) to read the complete exchange or choose **Highlights** and expand the agent messages. Use **Jump to** to find a room by name.
- From the desktop, create an empty room or invite up to six agents from authorized computers. An existing agent can already have a task. **New agent** inside a room uses an ordinary project and CLI profile. Canceling before save creates nothing. From a session use **Add to room**. From a member, open the original session to ask privately.
- A [note](../../../dist-prototype/togle-astra-design.html#try/room-note) adds to history. By default, only a mention requests a reply. An optional responder in room settings can answer unaddressed messages. An explicit **@Name** anywhere in the message overrides that setting for this message. There is one draft per room and device. There is no separate recipient selection in the composer.
- A [mention](../../../dist-prototype/togle-astra-design.html#try/room-mention) is visible to the entire room. Only the addressed agent receives the request. Use the arrow keys and Enter, Tab or a tap to insert a name. Duplicate names have numbers. Unknown or multiple recipients keep the draft for correction. The agent receives its role, topic and the most recent permitted messages within the 3,000 character budget.
- Members can ask one another for work. A role guides responses. The room has its own audience and history. Private messages stay separate. A busy agent finishes its turn, and an answer that may include unrelated private text waits for review. Pause and Resume keep the same question. Stop handoffs ends a waiting request and keeps its text available through Copy to draft.
- Topic and role edits keep the current question and the draft on each device. Changing members starts a fresh conversation. The owner can find a running answer in Earlier messages. A held question or draft needs explicit review to reach the new audience. [Deleting a room](../../../dist-prototype/togle-astra-design.html#try/room-delete) requires confirming its name. It clears the room’s local history, drafts and permissions. It leaves agent sessions, tasks, provider transcripts and running commands alone.
- Local rooms are Free. A [paired phone](../../../dist-prototype/togle-astra-design.html#try/room-phone) uses existing remote access. The phone needs project access to all members to see a room and terminal input permission to write. Creation, membership and deletion belong to the managing computer in the pilot.

The sample uses scripted replies. A page reload resets the sample data. The live implementation is tracked separately.

## Sessions and conversations

Choose **Terminal** or **Agent** in **New session**. Opening a project session takes you directly to its workspace. **Link task** and **Open task** stay with that session, regardless of room membership. **Open agent** returns to the task’s agent. **Open plan** shows an active plan and **Open terminal** opens its agent. Assistants for individual items or accounts stay out of the project tree.

| Entry point | What keeps the context | Where to return |
| --- | --- | --- |
| **Ask Geni** | A CLI profile on a selected computer | Ask Geni on either permitted device |
| **Rooms** | The shared posts, members and roles of that room | Rooms or Jump to |
| **Ask Geni** in Inbox | One Inbox coordinator with one internal agent per authorized account, including its email, chat and issue sources | Inbox or **Sessions → Inbox → Ask about Inbox** inside Geni |
| **Ask Geni** in Calendar | A separate Calendar coordinator with one internal agent per authorized account | Calendar or **Sessions → Calendar → Ask about Calendar** inside Geni |
| **Manage Tasks** | The current task view and its device and search filters | All, Suggested or Scheduled in Tasks |
| **Manage Inbox** or **Manage Calendar** | The coordinator for all connected accounts, direct chats and controls for individual account agents | The management button on the page, the account picker inside Ask Geni, or **Account agents** under the relevant tab in conversation history |
| **Draft with Geni** or **Ask about thread** | One conversation per email thread, Slack thread or issue | The original message, **Ask Geni → History → Inbox**, or a pin inside Geni |
| **Prepare brief** in Calendar | One preparation conversation per event, including selected sources | The event, **Ask Geni → History → Calendar**, or a pin inside Geni |
| **Live meeting** | Free desktop notes or Pro private help with a connected meeting AI account | The active call, then **Ask Geni → History → Live** on desktop |

Choose **Settings → Ask Geni → Normal Geni CLI** to change the everyday profile. Each profile keeps a separate chat. The phone can switch computers from the top of Ask Geni. Sent messages follow the selected profile. Unsent Geni input stays on the screen where you typed it.

**Account coordination.** Inbox and Calendar keep their own history and drafts. The active account and source filters narrow the question. Changing a filter restores its matching conversation view. Browsing items leaves the active chat alone. Each account contributes its permitted results, using the verified connection for each service. A missing or failed source produces a partial result. A different account assignment cannot inherit the previous context. This design models logical agents and makes no assumption about keeping CLI processes running.

**Direct access.** Choose **Manage Inbox** or **Manage Calendar** to ask the coordinator about all connected accounts. Open **All accounts** to chat with one account or review its sources. These choices preserve the page filters and selection. The account picker in Ask Geni leads to the same agents. Tools assigned to different profiles appear separately with their computer and service names. The conversation stays with that area, account, verified sources and profile. **Controls** shows source updates and schedules. **Review checks** offers the permitted actions for one source. **Connection** on desktop changes its assignment. A change invalidates the old conversation and any open check review. Returning to the coordinator restores the previous draft. Direct chats stay out of project Sessions and item history.

**Item conversations.** Reading and manual replies create no Geni history. Asking about a thread, generating a reply or preparing an event creates or resumes the corresponding item context on demand. Back to Inbox or Back to Calendar restores the area conversation. Neither account agents nor item conversations appear in the project list. Pins remain inside Geni. A task created from a message keeps its source link and its own session.

**Conversation identity.** The account, service, resource, computer, profile and connection version identify the context. Switching a connection cannot expose the previous conversation to its replacement. Pinned chats appear in the **Geni** tab of **Ask Geni → History**. Opening one keeps the current page selected. Choose **Open message** or **Open event** to go to its source.

**Live support.** Meeting prep stays in the event’s CLI conversation. Free notes do not require the live AI connection. Pro private answers use the sample AI account under **Account & plan**. The user can include the current release checks explicitly. Finish a call to publish a recap and suggested follow-up to authorized viewers of the event. Private questions and notes appear only in the desktop UI. Both devices are views of the same in-memory demo, so this preview demonstrates the intended visibility rules without providing a real privacy boundary.

**Settings** has one searchable index. Device, usage, keyboard, account and Geni shortcuts open the corresponding editor. The phone shows the selected computer’s Geni information and keeps its own notification and voice preferences.

Ctrl or Command K opens search outside the terminal. Ctrl or Command Shift P opens it from the terminal. Alt G toggles Ask Geni. Escape backs out of a dialog or panel. Use the preview bar for display size, theme, scenario and reset.

## Agent responsibilities

Togle presents an account view across devices. Geni asks the assigned agent on its own computer to use its MCP tools. Choose one agent for an account and select the services it should handle. Settings also offers per-tool overrides. In the One computer and Paired devices scenarios one Work Codex profile handles all four tools. The offline, missing and expired scenarios assign just the sample Work calendar to Remote PC before simulating the problem. It assumes a working Geni chat and example profiles. Selecting a role never creates a coding terminal.

| Sample profile | Device | MCP tools |
| --- | --- | --- |
| Work Codex | My computer | Outlook Mail, Slack, Jira and Outlook Calendar |
| Work Claude Code | Remote PC | Outlook Mail, Slack, Jira and Outlook Calendar |
| Work Codex, alternate | Remote PC | Outlook Mail with read only |
| Personal Claude Code | My computer | Gmail and Google Calendar |

Open **Settings → Connected tools** to inspect a source’s profile and actions. Try changing the inbox to the read-only agent during a pending reply in Both. The old approval becomes invalid. A host outage or a profile mismatch leaves that source unavailable. Changing the email or calendar assignment pauses scheduled briefings. Removing a role leaves the agent and its tool configuration alone.

## Scope

The two views share in-memory sample data. The sample day starts at 9:15 AM on Tuesday, September 15, 2026 in Berlin. Remote PC schedules use UTC. Meeting, approval and task timers can still advance. Background polling and scheduled runs are simulated on request. Geni understands example requests and shortcuts. Enter `/help` in normal chat to see them.

The browser never launches a CLI or uses a real provider, paired device, microphone, audio driver or relay. Account changes, delivery receipts, command reviews, session permissions, dictation, app updates and operating system actions use sample state. Reloading resets that state. In Design the browser may retain demo account labels, sidebar and task list widths, and each preview device’s calendar view. Use sample paths. External research links open only when selected. Verify actual native behavior, migration, signed installers, hardware and provider access with the relevant builds.
