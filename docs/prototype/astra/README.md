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
| #meetings | Choose Sources and include a task in a meeting brief. Finish sample notes and create a linked follow-up. |
| #terminal | Expand the session tree and try a pinned folder shortcut. Switch **Master agent** to **Terminal group** and back. Review the two local changes or split right. Try `git status`, `cargo test` or `npm run dev`. Start the same preview server in a second pane for help with the occupied port. |
| #devices | See which checks depend on each computer. Try asking Geni “What pauses if TSOL goes offline?” |
| #both | Answer a question on the phone. Check the count on both screens. Open Storefront on both sides to pass terminal control back and forth. |
| #phone | Try the same flows using the phone alone. Use the terminal icon in Today or Tasks for sessions. Ask Geni is in the header. Preview options contains the guided prompts and layout controls on a small screen. |
| #missing or #expired | Open Storefront launch review. Repair only the Work calendar agent’s MCP connection in Claude Code. |
| #offline | Reconnect TSOL from Devices and return to the original release session. |
| #research | Review the evidence, open the linked examples and inspect the usability test plan. |

On desktop, expand **Sessions** by computer, project, session and terminal. Use arrow keys to navigate from a focused row. Pin a project with the pin icon, or use the folder button beside the device to manage pinned paths and accounts. Each pinned folder has one-click shell, Codex and Claude Code launchers. The plus beside **Sessions** opens a form for other choices including Antigravity. On phones use the terminal icon in Today or Tasks. The bottom bar keeps Today, Tasks, Inbox and Calendar.

A **Terminal group** opens a shell. **Master agent** puts the selected CLI first and includes a shell. Run a command in the shell, then choose **Ask Codex** or **Ask Claude Code** to add the last command and output to the master draft. Review it before submitting. Switching to a group keeps the agent as an ordinary terminal. Its task still reaches the same CLI. Only the current input owner can switch types. The preview retains open tabs, history, drafts and split direction during conversion.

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

The two views share in-memory sample data. The clock is fixed to Tuesday, September 15, 2026 in Berlin. Geni matches a small set of requests and offers editable actions. MCP discovery and execution, agent setup, calendar writes, email, Slack replies, Jira comments, schedules, meeting recaps, terminals and handoff are simulations. The prototype has no access to actual accounts, microphones, devices, file systems or agent sessions. Reloading resets demo activity. The browser stores pinned folder paths, their demo account labels and each preview device’s calendar view locally when storage is available. Use sample paths. Unpin a folder to remove its saved shortcut. External research links only open when selected.
