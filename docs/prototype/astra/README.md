# Togle Astra

A standalone product design for the Rust desktop and mobile workspaces. Open [the prototype](../../../dist-prototype/togle-astra-design.html) locally in a modern browser. It runs from a file URL. The existing Togle prototype and native apps have separate entry points.

From the open-source repository root with the usual development dependencies installed, run

```sh
node docs/prototype/astra/build.mjs
node --test docs/prototype/astra/model.test.mjs
```

The build includes the Togle and Geni artwork, two embedded fonts, CSS and one bundled script. Only the generated Astra HTML is written under the ignored dist-prototype folder. The build never replaces Togle.html.

## Try the design

Use **Design notes** for the research, references, product decisions, a proposed usability study and six guided flows. Each flow resets the sample state. URL fragments also work on initial load.

| Fragment | What to try |
| --- | --- |
| #setup | Choose a mailbox, allow only email, then schedule from the first message. Try declining and resuming. Or skip to a shell. |
| #inbox | Ask “Am I free tomorrow at 3 PM?” Check the conflicting Personal slot. Pick an open time from Maya’s message and review the Work identity and guests. |
| #meetings | Choose Sources and include a task in the brief. Finish sample notes and create a linked follow-up. |
| #both | Make a task from an email and mark it done on the phone. Try taking and returning input in the same Storefront terminal. |
| #terminal | Enter help, git status or cargo test. Try split panes, search, focus mode and the original agent tab. |
| #expired | Restore only the Work calendar. |
| #offline | Reconnect TSOL from Devices. |
| #research | Review the evidence and usability hypotheses. |

Ctrl or Command K opens search outside the terminal. Ctrl or Command Shift P opens it from the terminal. Alt G toggles Ask Geni. Escape backs out of a dialog or panel. Use the preview bar for display size, theme, scenario and reset.

## Scope

The two views share in-memory sample data. The clock is fixed to Tuesday, September 15, 2026 in Berlin. Geni matches a small set of requests and offers editable actions. Account consent, calendar writes, email, schedules, meeting recaps, terminals and handoff are simulations. The prototype has no access to actual accounts, microphones, devices, file systems or agent sessions. Reloading discards changes. External research links only open when selected.
