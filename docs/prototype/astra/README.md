# Togle Astra

A standalone product design for the Rust desktop and mobile workspaces. Open [the prototype](../../../dist-prototype/togle-astra-design.html) locally in a modern browser. It runs from a file URL. The existing Togle prototype and native apps have separate entry points.

From the open-source repository root with the usual development dependencies installed, run

```sh
node docs/prototype/astra/build.mjs
node --test docs/prototype/astra/model.test.mjs
```

The build includes the Togle and Geni artwork, two embedded fonts, CSS and one bundled script. Only the generated Astra HTML is written under the ignored dist-prototype folder. The build never replaces Togle.html.

## Try the design

Use **Design notes** for the research, references, product decisions, a proposed usability study and seven guided flows. Each flow resets the sample state. URL fragments also work on initial load.

| Fragment | What to try |
| --- | --- |
| #setup | Choose Work, use Codex for Inbox and skip Calendar. Add the calendar agent when scheduling from the first message. Or skip to a shell. |
| #inbox | Ask “Am I free tomorrow at 3 PM?” Check the conflicting Personal slot. Pick an open time from Maya’s message and review the Work identity and guests. |
| #meetings | Choose Sources and include a task in the brief. Finish sample notes and create a linked follow-up. |
| #both | Make a task from an email and mark it done on the phone. Try taking and returning input in the same Storefront terminal. |
| #terminal | Enter help, git status or cargo test. Try split panes, search, focus mode and the original agent tab. |
| #missing | Rehearse fixing a missing Outlook Calendar MCP tool in Claude Code. |
| #expired | Restore only the Work calendar agent’s MCP connection. |
| #offline | Reconnect TSOL from Devices. |
| #research | Review the evidence and usability hypotheses. |

Ctrl or Command K opens search outside the terminal. Ctrl or Command Shift P opens it from the terminal. Alt G toggles Ask Geni. Escape backs out of a dialog or panel. Use the preview bar for display size, theme, scenario and reset.

## Agent responsibilities

Togle presents an account view across devices. Geni asks the assigned agent on its own computer to use its MCP tools. The preview proposes separate assignments for each verified mailbox and calendar. It assumes a working Geni chat and example profiles. Selecting a role never creates a coding terminal.

| Sample profile | Device | MCP tools |
| --- | --- | --- |
| Work Codex | Studio PC | Outlook Mail with read and send |
| Work Claude Code | TSOL | Outlook Calendar with read, create and update |
| Work Codex, alternate | TSOL | Outlook Mail with read only |
| Personal Claude Code | Studio PC | Gmail and Google Calendar |

Click the agent on a message or an event to inspect its profile and actions. Try changing the inbox to the read-only agent during a pending reply in Both. The old approval becomes invalid. A host outage or a profile mismatch leaves that source unavailable. Briefings require review after reassignment. Removing a role leaves the agent and its tool configuration alone.

## Scope

The two views share in-memory sample data. The clock is fixed to Tuesday, September 15, 2026 in Berlin. Geni matches a small set of requests and offers editable actions. MCP discovery and execution, agent setup, calendar writes, email, schedules, meeting recaps, terminals and handoff are simulations. The prototype has no access to actual accounts, microphones, devices, file systems or agent sessions. Reloading discards changes. External research links only open when selected.
