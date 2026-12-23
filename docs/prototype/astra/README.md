# Togle Astra

A standalone product design for the Rust desktop and mobile workspaces. Open [the prototype](../../../dist-prototype/togle-astra-design.html) locally in a modern browser. It runs from a file URL. The existing Togle prototype and native apps have separate entry points.

From the open-source repository root with the usual development dependencies installed, run

```sh
node docs/prototype/astra/build.mjs
node --test docs/prototype/astra/model.test.mjs
```

The build includes the Togle and Geni artwork, two embedded fonts, CSS and one bundled script. Only the generated Astra HTML is written under the ignored dist-prototype folder. The build never replaces Togle.html.

## Try the design

**Design** opens Today. The walkthrough above the workspace explains each change and suggests one action. **Research** opens a separate page with the design rationale, references, linked experiments and proposed usability tests. Returning to Design keeps the current state. Choosing an experiment in Research starts fresh.

| Fragment | What to try |
| --- | --- |
| #start or #setup | Type `pwd` before setup. Pick one Work agent, choose which of its Email, Slack, Jira and Calendar tools to use, then apply the plan. Or skip setup and keep using the shell. |
| #today | Answer the welcome screen question, review the next request and prepare for the team standup. |
| #tasks | Reply to a task, follow its agent to the original terminal and open the task again. |
| #inbox | Filter by Slack or Jira and review a reply in its original thread or issue. Return to All sources and open “Can we ship on Friday?” Choose **When checks pass** and **Watch checks**. The last simulated TSOL check finishes in about seven seconds. Review the new draft and its sending agent. Nothing sends automatically. |
| #calendar | Switch between **Agenda** and **Week**, visit Tasks and come back. Each preview device remembers its choice. In Week choose **Find a time**. Compare the suggested slots, change the duration and review guests before sending a simulated invitation. |
| #meetings | Include a task in a meeting brief. Start live support on desktop and finish with a linked follow-up. |
| #live | On desktop, try the sample standup. Pause, ask a private question, add a note and switch to Normal. Return to Live meeting and finish. The phone can read the finished recap in Calendar. |
| #settings | Search for a microphone, change the default agent profile or adjust phone access. The gear in Ask Geni opens its own section. |
| #terminal | Start a shell in storefront, run `pwd`, then use **Link task**. Choose an existing task and a master profile. Try a split or run `npm run dev` on the same port twice. |
| #devices | See which checks depend on each computer. Try asking Geni “What pauses if TSOL goes offline?” |
| #both | Answer a question on the phone. Check the count on both screens. Type in Storefront from either permitted screen. Ask Geni on Studio PC and open the same conversation on the phone. |
| #phone | Try the same flows using the phone alone. Use the terminal icon in Today or Tasks for sessions. Ask Geni is in the header. Preview options contains the guided prompts and layout controls on a small screen. |
| #missing or #expired | Open Storefront launch review. Repair only the Work calendar agent’s MCP connection in Claude Code. |
| #offline | Reconnect TSOL from Devices and return to the original release session. |
| #research | Review the evidence, open the linked examples and inspect the usability test plan. |

The desktop title bar keeps **Jump to** and **Ask Geni** immediately beside the Windows controls. Double-click the bar or use Maximize to hide the walkthrough and Restore down to bring it back. Minimize and Close only hide the simulated workspace. Restore or reopen it to continue with your draft.

Drag the right edge of the desktop sidebar to resize it. Drag left to show just the icons and right to bring the labels back. Double-click the divider to reset the width. You can also focus the divider with Tab and use the arrow keys. The preview remembers your width on this computer.

The session tree goes from computer to folder to group. Arrow keys navigate the tree. Each pinned folder has a terminal button that asks for a title and an agent button that asks for a title and a profile. Press Enter to accept the suggested title. Each opens a single tab. Use the plus beside Sessions for a different project. Phones keep Today, Tasks, Inbox and Calendar in the bottom bar and open sessions from Today or Tasks.

A **standalone group** can start with a shell or an agent. Its tabs appear in the main panel. **Link task** selects a task on the same computer and account or creates a new one. The running agent becomes the master. If there is only a shell, choose a profile and a new master opens first. The task’s requests and replies go to that agent. Unlink after stopping or completing active work. The conversation stays with the task, and all tabs, history and drafts stay in the group. Devices with input permission can type directly and keep independent drafts.

Each computer has one ongoing Geni conversation. The phone opens the selected computer’s conversation and can send requests to that computer. Changing context keeps the conversation. Switching computers on the phone keeps their histories and drafts separate. Access is managed per computer under **Devices & access**. An unavailable host never redirects input to a different one.

**Live meeting** is a desktop mode. It uses sample speech, tracks elapsed time and supports private questions, notes and pause or resume. Finishing publishes a sample recap and a suggested task. Only the desktop has access to live support, its private questions and notes. Normal Geni remains available during the call.

**Settings** has one searchable index. Device, usage, keyboard, account and Geni shortcuts open the corresponding editor. The phone shows the selected computer’s Geni information and keeps its own display and notification preferences.

Ctrl or Command K opens search outside the terminal. Ctrl or Command Shift P opens it from the terminal. Alt G toggles Ask Geni. Escape backs out of a dialog or panel. Use the preview bar for display size, theme, scenario and reset.

## Agent responsibilities

Togle presents an account view across devices. Geni asks the assigned agent on its own computer to use its MCP tools. Choose one agent for an account and select the services it should handle. Settings also offers per-tool overrides. In the daily scenario one Work Codex profile handles all four tools. The offline, missing and expired scenarios assign just the sample Work calendar to TSOL before simulating the problem. It assumes a working Geni chat and example profiles. Selecting a role never creates a coding terminal.

| Sample profile | Device | MCP tools |
| --- | --- | --- |
| Work Codex | Studio PC | Outlook Mail, Slack, Jira and Outlook Calendar |
| Work Claude Code | TSOL | Outlook Mail, Slack, Jira and Outlook Calendar |
| Work Codex, alternate | TSOL | Outlook Mail with read only |
| Personal Claude Code | Studio PC | Gmail and Google Calendar |

Click the agent on a message or an event to inspect its profile and actions. Try changing the inbox to the read-only agent during a pending reply in Both. The old approval becomes invalid. A host outage or a profile mismatch leaves that source unavailable. Changing the email or calendar assignment pauses scheduled briefings. Removing a role leaves the agent and its tool configuration alone.

## Scope

The two views share in-memory sample data. The clock is fixed to Tuesday, September 15, 2026 in Berlin. Geni matches a small set of requests and offers editable actions. MCP discovery and execution, agent setup, calendar writes, email, Slack replies, Jira comments, schedules, meeting recaps, terminals, account and device management, updates and operating system preferences are simulations. The prototype has no access to actual accounts, microphones, devices, file systems or agent sessions. Reloading resets demo activity. The browser stores pinned folder paths, their demo account labels and each preview device’s calendar view locally when storage is available. Use sample paths. Unpin a folder to remove its saved shortcut. External research links only open when selected.
