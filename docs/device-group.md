# One device group in Togle

## Where work lives

Windows, macOS, Linux and a VPS can run agents. A phone is a client of those hosts. It can keep its own personal checklist. Starting work from the phone always opens the reviewed CLI on a computer. All terminal tabs on the agent item stay with the same master session.

| View | Group behavior | What identifies an action |
| --- | --- | --- |
| Agents | Group the list by computer, then project. | The computer, its current pairing and the master session. |
| Tasks | Show personal and shared work together. Keep device filters and a Scheduled view. | The computer and original task, or the phone’s local entry with a link to its master. |
| Inbox | Show one list of authorized updates, grouped by status. A background worker stays available after its last update is handled. | The source computer, connection, report, item and current access. |
| Meetings | Show one chronological agenda for the authorized calendars. Allow filtering by calendar. | The source computer, calendar and event. A phone can review a brief or request preparation. Live meeting tools run on a desktop. |
| Ask Geni | Display the computer running Geni. On a phone, select one authorized host. Keep its account, model, permissions and conversation there. | The selected computer, connection, pairing and reviewed action. |

Changing the active terminal never changes the Inbox, agenda or Geni host. Grouping happens in the viewer, so reading an item does not copy a mailbox or meeting into every other computer. Only shared data from a current membership may enter the list. Each computer remains responsible for its own permissions. Devices with the same name and events with the same title can be different. Combine updates only when the service supplies a reliable common identity. A failed refresh affects only that source. Do not keep a revoked report on screen or use another host to retry an action.

In Inbox, show the service, computer and count for each shared background agent. Show urgent updates first. Sort handled items by time even when they were once urgent. The phone shows the next step directly in the list. A chevron opens a shared conversation. Summary access alone lets the reader see the update without opening a private thread.

Use the viewer’s clock for Inbox check times, the agenda, day filters and meeting details. A Wednesday meeting on a server can be on Thursday for the person holding the phone. Keep the date and time stable when a different calendar connects or goes offline. If an older host supplies only a text label, preserve that label without guessing the local date.

## One view of background checks

Use **Check status** in Inbox or Meetings to see the host, last update and next run. Show a failed check separately from the most recent good report. A shared status describes a connection that has published a report. The host also shows local connections waiting for a first result. A person can read a shared update without permission to set up or control the worker. Read access to Inbox covers Email, Slack, Jira and GitHub summaries. Setup of GitHub checks requires its own permission.

Selecting **Manage** for a check prepares an editable question for Geni. It includes the service and computer name. Private profile names, job identifiers, message contents and permissions stay out of that draft. A request naming a computer checks setup options on that computer alone. Expanding the list is an explicit choice.

## Meeting preparation

Viewing an agenda, requesting a brief and sharing the result are separate actions. The calendar owner chooses a profile, a project and any private sources on that computer. A phone with the necessary permissions can request a new brief from the same host. The phone sends the saved meeting reference. It cannot choose another profile, replace the prompt or add sources.

Show where preparation runs. When the brief is ready, name the computer where its owner can review it. Show the text only after the owner shares it. Each new brief needs a fresh sharing decision. Preparation runs privately and leaves the user’s agent list and terminals alone.

## Where a request runs

The phone shows **Geni runs on Work PC** above the conversation. When two devices have the same name, the group adds a number before the name. Numbers can change when membership changes. Work stays with the original device. Asking to open Inbox opens the group view on the phone. An action that needs interaction on another screen must identify the screen first. Requests for a model reply go to the chosen Geni host, including questions that lead to a shortcut, review or settings page. If the host is offline, preserve the draft for that host. Never resend it automatically or hand it to another computer.

For a new background job, suggest a paired VPS first when it has the requested integration, a usable profile, the required permissions and available capacity. A user's chosen device takes precedence. Keep an existing schedule on its owner. A change in availability calls for a fresh review. Never silently move a job, sign-in or API credential.

For example, a person can ask Geni on Work PC to check work email every weekday. Show the proposed account, worker, destination, cadence and time zone together. A confirmation for **Run on TSOL** is valid only on TSOL with those settings. If the service needs a sign-in, guide the person through it on that host. Show the result in the group's Inbox. Report completion only after the host acknowledges the change.

## Example of scheduling from a phone

Ask Geni on Work PC to “Review builds every weekday at 9 AM”. The model on Work PC answers. The phone asks each paired host for the scheduling options it can share. The device picker lists an eligible VPS first. Choosing TSOL shows its shared project, available agent and first run in TSOL’s time zone. The form identifies both computers.

To pick the worker in the request, ask “Review builds every weekday at 9 AM on TSOL”. The host name follows the time. Togle keeps “on staging” in a request like “Review builds on staging every weekday at 9 AM”. If TSOL is missing or hasn’t granted access, the request stays unassigned. “On this computer” means the host that is answering Geni, even when you ask from the phone.

Opening a scheduling form can check the allowance of an idle account on a computer that allows scheduling. The form requests a check only for the devices under consideration. After you select one, the form checks only that computer. Viewing the list in Tasks alone does not contact the provider.

Review the instructions and choose **Schedule job**. The phone sends that request directly to TSOL. Work PC keeps answering Geni. Nothing opens on its desktop and it receives no second job. If TSOL goes offline before the receipt arrives, check its Scheduled list before sending again.

Other devices with schedule controls can see the job, check run history, pause, resume or request a run. Instructions stay out of the shared list. Reopening the draft for editing or removing the job remotely requires the original creating device and its current grants. An Inbox or Calendar agent can be removed only on the computer that runs it. A paired device can pause it. Local editing on the execution host transfers ownership there after saving.

## Setup and trust

Geni should handle the routine steps of finding compatible hosts and preparing settings. Give the person one review for actions that start recurring work or change access. Never send an invitation, password or sign-in code through a chat model. Connect a new VPS through the existing trusted device enrollment and keep it a worker. Hosting Geni must not give a VPS the ability to enroll other devices, issue itself permissions or read a different computer's private data.

On the managing Dev desktop, the VPS setup form can grant or remove access to the server’s shared project for that desktop or a paired phone. The desktop shows current permissions before any change. The VPS checks its own group membership, the managing computer, the recipient, the project and the previous grants again on confirmation. Access for the desktop and access for each phone are separate. A change never moves an account or launches work.

Manage a phone’s access to Geni separately from the project. The managing Dev desktop can choose an existing Codex sign-in for an unconfigured VPS. Connecting a profile grants no phone access. Each phone needs its own approval to ask questions and a separate approval to read, add to and clear saved history. Neither step opens the VPS’s terminal to the phone. The user chooses the answering host on the phone.

A phone is often where the person reviews and approves work. Losing the phone, removing it, changing the group or changing permissions must invalidate the old approvals. Keep live audio, capture and meeting participation off the phone. Showing a brief requires permission from its source.

This document describes the product design. See [native verification](native-rust-plan.md) for tested behavior and outstanding checks.
