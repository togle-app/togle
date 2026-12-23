# Ask Geni

Geni is Togle’s assistant. Open **Ask Geni** in the title bar of the desktop window or in the tab bar of the phone. Ask in plain words, or type `/` to see the commands and your own skills. Geni opens the matching part of Tasks, Agents, Inbox, Meetings or Settings.

Geni needs an AI model. Your coding agents keep their own sign-ins and work without Geni.

## Connect an AI model

Open **Settings → Accounts** on the computer where Geni should run.

- **Sign in with ChatGPT** uses the plan of a named Codex profile.
- **Use a key** takes a key for Claude, OpenAI, Gemini, Grok, Kimi or another OpenAI-compatible service, such as OpenRouter. A model on this computer works without a key.

Togle saves a key after the service has listed a model with it. **Manage AI connections** holds more accounts. Type `/models` to choose the model for chat and planning, or **Automatic** to follow the connection. Your agents keep their own models.

Live captions, transcripts of recordings and online dictation need an OpenAI key.

## Choose where Geni runs

On the phone, open **Ask Geni**. When only one computer or server allows Geni, Togle selects it. Otherwise you choose one. The header names the computer that answers. Each computer has its own AI connection, account, preferences and history. Every question goes to the computer that you chose.

If that computer is offline or its model can’t answer, your question stays in the message box. Togle doesn’t send it to another computer. When you switch, **Keep my draft** takes you back to the first computer. **Discard draft and switch** removes the question.

If the phone shows **Phone access is off**, open **Settings → Devices** on that computer, select the phone and choose **Review Geni access**. For a server, open **Share a VPS project** on the managing computer, select the phone and choose **Ask Geni on this VPS**. The [host commands](../native/README.md#device-enrollment) do the same without a window.

With **Share Ask Geni history**, the phone can read, add to and clear the saved conversation. Without it, the computer remembers the last six exchanges with this phone for twenty minutes.

Inbox and Meetings on the phone open the [group view](device-group.md). Each computer shares only what the phone may see.

## Ask and review

Geni can read your sessions, to-dos, schedules, meetings, inbox, paired computers and usage. It reads at once and answers.

| You say | What Geni does |
| --- | --- |
| “What are my agents doing?” | Reads the state of the sessions and tells you which ones need you |
| “What did the export agent finish?” | Reads the last messages of that session, or lets you choose when several match |
| “Tell the tests agent to look at the login first” | Prepares a message to that session |
| “Start Codex on the failing import” | Prepares a new session with this task |
| “Review the builds every weekday at 9 AM on TSOL” | Prepares a schedule on the computer TSOL |
| “Where do I connect my API account?” | Opens the page |

Every change is a review first. It names the computer and shows what will happen. Nothing changes until you confirm it. A review works once and for a short time, and it expires when something in it changes. A busy agent gets a message after its turn.

**Decisions** lists the questions and commands that wait for you. **Activity** lists the changes that you confirmed and the latest runs.

Geni can turn on YOLO for a session on its own computer. It then ends with the turn or after ten minutes.

Geni can also read conversations that agents keep outside Togle. It never writes to them.

With a model that supports tools, Geni can use `togle_ui`. It sees the name of the current page and the places that it can open, and it can fill in a draft for a job, a meeting, a to-do, a goal or a skill. It gets no picture of the screen and can’t submit a form.

## Notices

Geni shows what needs you above the message box. The computer finds this without a model:

- An agent waits. Choose **Answer** for a question or **Review** for an approval to open its session.
- Several agents ask the same question.
- Two agents work on the same thing, or one cleans up a project that another one uses.
- A scheduled run is ready, failed or was skipped.
- The inbox has a decision for you.
- An allowance runs low.
- A meeting in the next 24 hours has no brief yet.

A notice counts as read once you have seen it. It stays until the matter is settled.

## Commands

| Command | What it does |
| --- | --- |
| `/activity` | Tells you which agents work and what is scheduled |
| `/updates pricing` | Lists the live agents, filtered by title, project, computer, status or agent |
| `/goal <outcome>` | Coordinates several sessions |
| `/checks` | Opens the To-do checks. Add `hourly`, `daily` or `off` |
| `/scheduled` and `/schedule-agent <work>` | Opens the scheduled jobs or prepares a new one |
| `/tasks`, `/agents`, `/inbox`, `/meetings` | Opens the page |
| `/model` and `/models` | Shows the model or lets you choose another one |
| `/memory` and `/remember <preference>` | Opens your preferences or adds one |
| `/skills` and `/create` | Opens your skills or adds one |
| `/connect-profile` | Adds an agent sign-in on this computer. The phone has no such command |
| `/setup-vps` | Shows how to add a server to your devices |
| `/email-agent`, `/slack-agent`, `/jira-agent`, `/github-agent`, `/calendar` | Sets up a background check |
| `/settings` | Opens the name, the preferences and the saved chat |
| `/help` | Shows what you can ask |

Plain sentences do the same, such as “open inbox” or “check my to-dos daily”.

## Coordinate several agents

1. Type `/goal Ship the pricing page by Friday`. Geni suggests sessions for it. Select up to 12. **Show agents on other computers** adds paired computers that share Chat.
2. **Save goal** follows the sessions on this computer without a model. **Save & plan** or **Plan next steps** sends the goal and up to two recent messages of each session to the model.
3. Read the suggested messages, up to five. **Send to agent** delivers one message to one session.
4. **Review blocker** opens a session that waits. **Edit goal** changes the outcome or the sessions, and also clears the goal. The agents keep running.

An idle agent doesn’t prove that the goal is reached. Check the results in the sessions.

## Work through Tasks

1. Say “Work through my to-dos” or type `/checks`. Choose up to 12 unassigned tasks in the order that you want.
2. Review the agent, the computer, the folder and the remaining allowance.
3. **Start task** opens one agent and links it to the task. **Start first and queue** starts one more at each check, after the agent before it has replied and finished. The queue needs a Codex subscription with a recent reading above the 10% reserve.

**Hourly**, **Daily** and **Off** set how often the computer checks the list. Daily checks use its local time, and a running meeting defers them. **Clear queue and save** ends the queue. Agents that already started keep running.

A phone uses the list of the chosen computer once **Allow To-do checks** is on for it. Personal tasks on the phone stay separate.

## Set up my team

Geni has setup guides for a team of background agents. Ask “Help me set up my team” or name one service. Geni reads the matching [guide](../native/host/src/geni/skills) and takes you through it one step at a time.

| Command | Agent |
| --- | --- |
| `/connect-profile` | A separate Claude Code or Codex sign-in for the agent |
| `/email-agent` | Finds mail that needs a decision and drafts private replies |
| `/slack-agent` | Finds unanswered mentions and drafts replies |
| `/jira-agent` | Finds blocked tickets, deadlines and missing owners |
| `/github-agent` | Finds review requests and failed checks |
| `/calendar` | Reads upcoming meetings |

Each check uses the MCP connection of a CLI profile. Connect the service in that CLI first, for example with the guides for [Gmail](https://developers.google.com/workspace/gmail/api/guides/configure-mcp-server), [Atlassian](https://support.atlassian.com/atlassian-ai-gateway/docs/get-started-with-the-atlassian-remote-mcp-server/), [Slack](https://docs.slack.dev/ai/slack-mcp-server/connect-to-harnesses/) and [GitHub](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/customize-copilot/extend-copilot-with-tools-and-context/set-up-the-github-mcp-server). Give it read-only access where the service offers that. Keep keys and passwords out of the chat.

## Background checks

Ask “Set up my Inbox and Meetings”, name one service, or type its command. Geni opens a review for each service. **Run on** names the computer that does the check. It can be a different one than the computer where Geni answers.

An existing connection comes first. For a new check, Togle recommends a server that stays on. Name a computer in your question to use that one, or choose **Show all devices**. **Check once** reads one time. **Check now and schedule** reads and then turns on the recurring check. Email, Slack, Jira and GitHub are checked at 9:00 on weekdays and the calendar every 30 minutes, in the time zone of that computer.

A recurring check needs a Codex profile with a recent subscription reading above the reserve. Claude Code and Hermes can check once on the computer itself.

**Check status** in Inbox and Meetings shows the last update and the next check of each source. A failed check leaves the earlier results in place. **Remove agent** in **Tasks → Scheduled** ends a check.

A phone or another computer needs a separate permission to set up checks. Taking it back pauses the checks that this device set up. They stay off when you allow it again, until you choose **Verify again and schedule**. The [native guide](../native/README.md#background-checks-in-ask-geni) lists the permissions.

To add a server, ask “Help me set up Togle on my VPS” on the managing computer. [Development](development.md#pair-devices) describes the form in Togle Dev, and [Linux without a desktop](reach.md#linux-without-a-desktop) has the install command.

## Scheduled jobs

Open **Tasks → Scheduled** or ask “Show my scheduled jobs”. **Schedule a task** takes a title, instructions, an agent, a project folder and a time. A job runs once, daily or on weekdays. Open its row to see the next run and the reports, or to run, pause, edit or remove it. The computer has to be awake with its host running. A missed run is skipped.

Automatic runs need a Codex profile with a recent subscription reading above the reserve. With other profiles you can use **Run now**.

## What Geni learns

Type `/memory` to see what Geni remembers. Say “Remember that I want blockers first” or type `/remember Keep meeting replies to one sentence`. Choose **Managing agents**, **Meetings** or **Everywhere** and then **Save preference**. Geni keeps up to 20 preferences of 240 characters. Up to five of them go to the model with a question. What you ask for in the question comes first.

**Learn my habits** is on by default. Geni then adapts in three ways:

| What you do | How Geni adapts |
| --- | --- |
| Ask twice for shorter answers or for bullets | It answers that way from then on. When you correct the answer of a skill within ten minutes, only that skill changes. The opposite correction ends the habit. |
| Ask for the same thing three times on at least two days | It offers **Review skill** with a draft. When only a quoted name at the end differs, the draft has `{input}` in its place. |
| Use a skill twice with success | The skill moves up in the `/` menu. |

**Ignore** stops the use of a habit and **Forget** removes it. Turning off **Learn my habits** pauses learning and the use of preferences. **Reset memory** clears both. Your conversations, skills and schedules stay.

A habit expires after 90 days. Geni stores fingerprints, IDs and times for it and takes the words from the saved conversation. Clearing the conversation therefore also removes its skill suggestions. A preference or a habit never grants access and never starts work.

## Make a skill

A skill saves instructions under a short name. Choose **Create skill** in the `/` menu. For example, save `Get updates from {input}` as `progress` and then type `/progress Claude`. The phone uses the same skills. Edit or delete them under `/skills`. A skill gives Geni no additional permission.

## Prepare and run a meeting

Type `/meetings` or open **Meetings**. Create a meeting in Togle or open an event from a connected calendar.

1. **Choose sources** selects the sessions and inbox reports for the brief.
2. **Prepare meeting** asks the agent profile that you choose to write it. The brief stays private on this computer.
3. **Ask Geni** in the meeting opens a separate conversation about it.

A phone can read a brief after you choose **Share preparation with paired devices**. With **Allow paired devices to prepare this meeting** it can ask for a new one.

A voice build also has **Meeting audio**. Start it after everyone agrees. **Start recording** saves the sound of your microphone encrypted on this computer. **Start with live captions** also sends it to OpenAI for the text. **Transcribe with OpenAI** does that later for one recording. Togle doesn’t record the other side of a call.

After you stop, **Review recap** saves your summary and its follow-ups. The follow-ups appear in **Tasks → Suggested**, where you can add them to your tasks.

## Check a calendar through an agent

Open **Meetings → Calendars** and choose **Use an agent’s calendar**, or type `/calendar`. Select a CLI profile that has a calendar MCP connection. The first check reads the primary calendar from yesterday through the next seven days. With a Codex subscription, **Check every 30 minutes after setup** keeps it current.

These events are read-only in Togle. Change them in your calendar. **Remove agent** stops the checks and removes the events. Meetings that you saved, and their notes, stay.

### How service checks work

A check starts the CLI of the chosen profile in the background. Togle sends it a JSON-RPC request with an ID and asks it to use its own MCP connection. `inbox.list` asks for at most five decisions of one service. `calendar.list` asks for at most 32 events in a time range. The instructions ask for reading only and leave out message bodies, contact details, attendees and secrets.

The agent has to answer with one JSON reply that carries the same ID. A reply that is missing, malformed or too large changes nothing in Togle. A partial calendar can add and update events. Only a complete one can remove events. After a temporary error of the service, the next check runs as planned. An invalid reply, a missing sign-in or a different account turns the recurring check off. [Request and reply](../native/host/src/services.rs)

The CLI and its MCP server decide what the agent may do, so use read-only access. An agent can overlook something. Check the original service before you act on something urgent.

## Data

Geni keeps its conversation, connections, goals, preferences, skills, checks and activity in encrypted files on the computer where it runs. [How Togle is built](product-architecture.md#where-the-data-is) lists them. **Clear this chat** in the settings of Geni clears the conversation.

The connection that you chose receives your question and what Geni read to answer it. This can include titles, recent messages, tasks and meeting notes. Check the terms of that service before you use it with company data.

## For developers

[registry.rs](../native/host/src/server/geni_work/registry.rs) lists the operations that Geni can use, and the files beside it check access and prepare reviews. `cargo test --locked -p togle-native-host --features geni-api geni`, run in `native/`, tests them with a pretend model. No test asks a real service.
