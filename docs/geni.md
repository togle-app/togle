# Ask Geni

Geni is Togle’s assistant. Open **Ask Geni** in the desktop window, with **Alt+G**, or at the top of a page on the phone. Ask in plain words, or type `/` to see the commands and your own skills. Geni opens the matching part of Tasks, Sessions, Inbox, Calendar or Settings.

Geni needs an AI model. Your coding agents keep their own sign-ins and work without Geni.

## Connect an AI model

Open **Settings → Account & plan** on the computer where Geni should run.

- **Sign in with ChatGPT** uses the plan of a named Codex profile.
- **Use a key** takes a key for Claude, OpenAI, Gemini, Grok, Kimi or another OpenAI-compatible service, such as OpenRouter. A model on this computer works without a key.

Togle saves a key after the service has listed a model with it. You can connect more than one account. Type `/models` to choose the account and the model for chat and planning, or **Automatic** to use the usual model of the account. The same list is under **Models by task**. Your agents keep their own models.

Live captions, online transcription and online dictation need an OpenAI key. Your computer can transcribe a meeting recording without an AI account.

## Choose where Geni runs

On the phone, open **Ask Geni**. When only one computer or server allows Geni, Togle selects it. Otherwise you choose one. The header names the computer that answers. Each computer has its own AI connection, account, preferences and history. Every question goes to the computer that you chose.

If that computer is offline or its model can’t answer, your question stays in the message box. Togle doesn’t send it to another computer. When you switch, **Keep my draft** takes you back to the first computer. **Discard draft and switch** removes the question.

If the phone shows **Phone access is off**, open **Settings → Devices & access** on that computer, select the phone and turn on **Allow Geni on phone**. For a server, open **Share a VPS project** on the managing computer, select the phone and choose **Ask Geni on this VPS**. The [host commands](../native/README.md#device-enrollment) do the same without a window.

With **Share Ask Geni history**, the phone can read, add to and clear the saved conversation. Without it, the computer remembers the last six exchanges with this phone for twenty minutes.

Inbox and Calendar on the phone open the [group view](device-group.md). Each computer shares only what the phone may see.

## Ask and review

Geni can read your sessions, to-dos, schedules, meetings, inbox, paired computers and usage. It reads at once and answers.

| You say | What Geni does |
| --- | --- |
| “What are my agents doing?” | Reads the state of the sessions and tells you which ones need you |
| “What did the export agent finish?” | Reads the last messages of that session, or lets you choose when several match |
| “Tell the tests agent to look at the login first” | Prepares a message to that session |
| “Start Codex on the failing import” | Prepares a new session with this task |
| “Review the builds every weekday at 9 AM on Studio server” | Saves a schedule on the computer with that name |
| “Where do I connect my API account?” | Opens the page |

Togle saves a schedule from such a sentence at once, and you can change or remove it in **Tasks → Scheduled**. Every other change is a review first. It names the computer and shows what will happen. Nothing changes until you confirm it. A review works once and for a short time, and it expires when something in it changes. A busy agent gets a message after its turn.

A review offers **Allow once** only when it shows the whole command, its folder and any warning. A command that is too long, holds a password or hidden characters, or belongs to an earlier version of Togle on another computer gets **Open session** and **Refuse**. The review says why. The same rule covers plans and YOLO. If the agent asks for something else before you confirm, Togle refuses the decision and asks you to review it again.

**Decisions** lists the questions and commands that wait for you. **Activity** lists the changes that you confirmed and the latest runs. Press **Show earlier activity** to read further back. A row that Geni found itself has a cross that takes it off the list.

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
| `/goal <outcome>` | Plans work for two agents |
| `/checks` | Opens the automatic tasks. Add `hourly`, `daily` or `off` |
| `/scheduled` and `/schedule-agent <work>` | Opens the scheduled jobs or prepares a new one |
| `/suggested` | Opens the suggested tasks |
| `/tasks`, `/agents`, `/inbox`, `/meetings` | Opens Tasks, Sessions, Inbox or Calendar |
| `/models` | Opens the models for chat and planning |
| `/memory` and `/remember <preference>` | Opens your preferences in the settings or adds one |
| `/skills` and `/create` | Opens your skills in the settings or adds one |
| `/connect-profile` | Adds an agent sign-in on this computer. The phone has no such command |
| `/setup-vps` | Shows how to add a server to your devices |
| `/email-agent`, `/slack-agent`, `/jira-agent`, `/github-agent`, `/calendar` | Sets up a background check |
| `/clear` | Clears the conversation after you confirm |
| `/settings` | Opens the settings of Geni |
| `/help` | Shows what you can ask |

Plain sentences do the same, such as “open inbox” or “check my to-dos daily”.

## Talk to a team

Open **Teams** in the desktop sidebar or press **Alt+7**. Choose **New team**, describe who should lead and who should help, then choose **Review team**. You can also pick the sessions yourself. Check the names, computers, profiles and levels, then choose **Create team**. Saving the team opens its conversation. Nobody starts work until you ask.

- **In the room**, ask a question or give the team work. Press **Enter** to send or **Shift+Enter** to add a line. The lead gets your message and recent exchanges from this team. The lead can bring in teammates and reply here. Send your next message in the same room, even after the last request ends.
- **Sent** means Togle saved your message. **Working** means the lead confirmed it. If the lead can’t start automatically or hasn’t picked it up after a minute, choose **Open** beside the message to check the session. Your message stays in the room. You don’t need to send it again.
- **Open lead** takes you to the lead's original session. The lead can assign work from your request there. Teammates see what the lead sends them. The team page can show which roles are working on a private request. It keeps the original conversation and the private reply out of room history.
- **Status** in the message box shows what is waiting or running. **Stop** ends further delegation for one request. If several are open, choose which one to stop or type **Stop all**. Commands already running can finish.

The team keeps its roles and levels between requests. Level 0 is highest. A lead can assign work to a member with a larger number. Peers can discuss it. If the same people work together on more than one team, name the team so the lead can select the right one.

## Let two sessions work together

Start Claude Code and Codex from Togle. Give one a task such as “Ask the reviewer on my laptop to check the fix, then run the tests.” The two agents can exchange messages and work within their existing roles, even if they use different profiles or project folders. You do not need to introduce them, repeat the task in a second chat or approve each reply. There is no fixed turn count.

In **Sessions**, right-click a session or press **Shift+F10** and choose **Agent messages** to see the sender, computer and receipt. Supported Codex and Claude Code sessions use a private signal to check for work automatically. Togle sends no keystrokes and adds no request in your name. The agent reads the message through its own mailbox tool.

You can start with an empty terminal or **Continue** an existing conversation. Leaving an ordinary agent idle keeps it running. A session you explicitly stop stays stopped. Use **Pause automatic pickup** in **Agent messages** to keep the session open while holding automatic turns. Choose **Resume automatic pickup** when ready. Automatic turns use the selected profile’s allowance.

If you started a Codex terminal outside Togle, close that terminal before choosing **Continue** in Togle. Automatic pickup works when Togle can verify the original interactive conversation, project and profile and the installed Codex supports it. Editor conversations, forks and imported history don’t gain that access from discovery.

Typing in the terminal, an approval, a sign-in prompt or a running turn takes priority. A separate draft in Togle stays untouched. Automatic command approval (YOLO) also blocks an automatic turn. If the session has message tools but no supported wake signal, it can read the mailbox on its next turn. You can check the status in **Agent messages**.

- **Waits to be read** means the receiving agent has not picked it up. Togle leaves drafts, approvals and sign-in prompts alone. A full queue refuses a new request and keeps the earlier ones.
- **Received** means the agent picked up the message, or an older host delivered it to the session history. A signal alone leaves the message waiting. Check the reply to see what the agent actually did.
- **Unknown** means delivery could not be confirmed. Check the receiving session before asking again.
- Messages held by an older host stay saved. Choose **Send once** or **Dismiss** for those messages.

**Progress sharing** is optional. It lets an agent read the other session’s latest report and recent chat. Choose an agent, check the direction and select **Share progress** or **Private**. Turning it off still allows messages. Existing Geni links have their own progress settings.

### Across computers

Both hosts must be paired, awake and connected for delivery. An agent on a paired VPS can start a conversation with a desktop agent or reply to one. The receiving host checks access and decides when its agent can pick up the message. A connection alone does not establish that the agent has read it.

Receiving a message grants no access to the terminal, files or private chat. Each agent uses its own tools and existing automatic approval settings. Only you can make decisions that require your approval.

Use **New session** to start a supported agent with Togle’s [tools](agents-on-this-computer.md#tools-for-agents). No separate installation is needed. A CLI started by hand in a shell, or an agent without the message tools, cannot take an assignment this way. Togle leaves its prompt alone. **Settings → Tasks & terminal → Sessions → Agent messaging** controls new Claude Code and Codex sessions. Running sessions keep their tools until they restart.

### What an agent cannot change

Any program under your operating system account can connect to Togle's host. The host asks the system which program connected. If one of its agent sessions started that program, the program can make certain read requests and use its own session tools. It cannot act as you to change access, accounts, devices or sessions, approve requests or send keystrokes and chat replies to another terminal. The same applies when the system does not say which program it is. A Togle window that an agent opened can only look, and says so. Open Togle yourself to make changes. When such a program looks at a terminal, Togle doesn't treat it as opened by you. A request from a helper agent stays in Chat until you open the terminal.

Claude Code, Codex and Hermes can still start a session with `togle run` when Togle opened them. The new session shows which agent wrote its task.

This check covers the direct way to the host. It does not separate programs that run under the same account. A program can leave its Windows job or Unix session, for example through a scheduled task, or change files that your account can change. The host also does not recognize an agent that runs in a terminal outside Togle.

Working together between sessions is free. Removing a paired computer ends progress sharing and stops pending messages from reaching its sessions. Pairing it again leaves those messages withdrawn. Geni sessions with agents on that computer pause until you resume them. A connection through Togle's own relay needs an account with Pro, a trial or an invitation. Your own agents and provider accounts still handle the work.

## Let two agents work on a goal

1. Type `/goal Ship the pricing page by Friday` and choose **Review plan**, or press **Plan a goal**. One agent implements and another one reviews.
2. Check the project folder. **Customize plan** changes the computer, both agents and their instructions.
3. **Start plan** starts the first agent. The reviewer follows once the first one is done.
4. The goal stands on Today and with its task. Open it to see how far it is, or to pause, resume or stop it.

You mark the goal done yourself. Read the change and the review before you do.

`/updates` lists the sessions that fit your words and opens them. It asks no model and sends no messages.

## Work through Tasks

1. Say “Work through my to-dos” or type `/checks`. Choose up to 12 unassigned tasks in the order that you want.
2. Review the agent, the computer, the folder and the remaining allowance.
3. **Start task** opens one agent and links it to the task. **Start first and queue** starts one more at each check, after the agent before it has replied and finished. The queue needs a Codex subscription with a recent reading above the share in **Keep in reserve**, which is at least 10%.

**Hourly**, **Daily** and **Off** set how often the computer checks the list. Daily checks use its local time, and a running meeting defers them. **Clear queue and save** ends the queue. Agents that already started keep running.

A phone uses the list of the chosen computer once **Allow automatic tasks** is on for it. Personal tasks on the phone stay separate.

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

A GitHub check can also use the GitHub CLI of the computer. The setup offers **GitHub CLI on this computer** when `gh` is signed in there, the project has a remote on github.com and the Codex profile has no GitHub server of its own. You choose it, and the check keeps this source until you choose another one. Togle itself asks `gh` for open pull requests, their checks, the checks and runs of the default branch, and releases. It asks only about the repository that you chose. The agent gets the answers as text. Togle doesn’t read or store the sign-in.

## Background checks

Ask “Set up my Inbox and Calendar”, name one service, or type its command. Geni opens a review for each service. **Run on** names the computer that does the check. It can be a different one than the computer where Geni answers.

An existing connection comes first. For a new check, Togle recommends a server that stays on. Name a computer in your question to use that one, or choose **Show all devices**. **Check once** reads one time. **Check now and schedule** reads and then turns on the recurring check. Email, Slack, Jira and GitHub are checked at 9:00 on weekdays and the calendar every 30 minutes, in the time zone of that computer.

Mail and tickets can contain instructions from strangers, so Togle limits the agent during a check. It can’t run commands, change files or open web pages, whatever its profile allows. It gets only the MCP tools on a fixed list of tools that read, and the setup shows this list. A tool that isn’t on it is refused. If your MCP server uses other names for its tools, the check can’t read and fails. This works for Codex and Claude Code. Hermes can’t be limited to single tools: its checks can use every tool of its MCP connections, also one that sends or deletes. The setup and **Check status** say that. Claude Code needs version 2.1.248 or newer for this. [Scheduled jobs](#scheduled-jobs) have limits of their own.

A recurring check needs a Codex profile with a recent subscription reading above the reserve. Claude Code and Hermes can check once on the computer itself.

If the computer sleeps or Togle stops, checks pause. When the host is back, Togle tries each overdue recurring check once, even if it missed several days. The same permissions, profile availability and allowance checks still apply. To keep checking while you’re away, set up the checks on a computer that stays awake and runs Togle.

**Check status** in Inbox and Calendar shows the last update and the next check of each source. A failed check leaves the earlier results in place. When a check fails or is overdue, or its computer is offline, the source says that its latest status isn’t verified and when its report was made. A check through GitHub CLI also says what was in the way, such as a missing sign-in, a repository that it can’t open or a request limit. **Remove agent** in **Tasks → Scheduled** ends a check.

A phone or another computer needs a separate permission to set up checks. Taking it back pauses the checks that this device set up. They stay off when you allow it again, until you choose **Verify again and schedule**. The [native guide](../native/README.md#background-checks-in-ask-geni) lists the permissions.

To add a server, ask “Help me set up Togle on my VPS” on the managing computer. [Development](development.md#pair-devices) describes the form in Togle Dev, and [Linux without a desktop](reach.md#linux-without-a-desktop) has the install command.

## Scheduled jobs

Open **Tasks → Scheduled** or ask “Show my scheduled jobs”. Write the work and its time into the box at the top, such as “Review builds daily at 9 AM”, and choose **Schedule task**. The job goes to a paired server if it can take the job. To choose the agent, the project folder and the time yourself, type `/schedule-agent` with the work in Ask Geni. A job runs once, daily, on weekdays or weekly. Open its row to pause, edit or remove it. **Details** has **Run now**, and **Run history** lists the reports. The computer has to be awake with its host running. A task more than 15 minutes late is skipped.

A job starts the CLI of its profile in a session of its own. Codex runs with `--sandbox read-only`: it can read the project and can’t change it. Claude Code and Hermes keep the rights of their profile.

Automatic runs need a Codex profile with a recent subscription reading above the reserve. With other profiles you can use **Run now**.

## What Geni learns

Type `/memory` or open **Settings → Ask Geni** to see what Geni remembers. What it learned from your choices is under **Habits**. Say “Remember that I want blockers first” or type `/remember Keep meeting replies to one sentence`. Choose where it counts and then **Save preference**. Geni keeps up to 20 preferences of 240 characters. Up to five of them go to the model with a question. What you ask for in the question comes first.

**Remember preferences** under **Settings → Ask Geni** is on by default. Geni then adapts in three ways:

| What you do | How Geni adapts |
| --- | --- |
| Ask twice for shorter answers or for bullets | It answers that way from then on. When you correct the answer of a skill within ten minutes, only that skill changes. The opposite correction ends the habit. |
| Ask for the same thing three times on at least two days | It offers **Review skill** with a draft. When only a quoted name at the end differs, the draft has `{input}` in its place. |
| Use a skill twice with success | The skill moves up in the `/` menu. |

**Ignore** stops the use of a habit and **Forget** removes it. Turning off **Remember preferences** pauses learning and the use of preferences. **Reset memory** clears both. Your conversations, skills and schedules stay.

A habit expires after 90 days. Geni stores fingerprints, IDs and times for it and takes the words from the saved conversation. Clearing the conversation therefore also removes its skill suggestions. A preference or a habit never grants access and never starts work.

## Make a skill

A skill saves instructions under a short name. Type `/create` to add one. For example, save `Get updates from {input}` as `progress` and then type `/progress Claude`. The phone uses the same skills. Edit or remove them under **Settings → Ask Geni**, which `/skills` opens. A skill gives Geni no additional permission.

## Prepare and run a meeting

Type `/meetings` or open **Calendar**. Create a meeting in Togle or open an event from a connected calendar.

1. **Sources** beside **Meeting prep** selects the sessions and inbox reports for the brief.
2. **Prepare brief** has Geni write it. To use one of your agent profiles, select **Choose an agent** and then **Prepare meeting**. The brief stays private on this computer.
3. **Ask about event** opens a separate conversation about the meeting.

A phone can read a brief after you choose **Share brief**. With **Allow paired devices to prepare this meeting** it can ask for a new one.

A voice build can also record a meeting. After everyone agrees, choose **Start notes** and confirm. Togle saves the microphone recording encrypted on this computer. It doesn’t record the other side of a call. A recording can have 16 hours, at about 346 MB an hour. From 15 minutes before that limit or a full disk, the window says when the recording stops. What was recorded stays. Live captions are a choice of their own and part of **Start live support**. They send the microphone audio to OpenAI.

After the meeting, that computer can write the transcript with its own speech recognition. The audio stays there. Without an OpenAI key the transcript starts by itself; with one, choose **Transcribe locally**. If speech recognition is missing, the page shows its size and downloads it only after a click. Local transcription never switches to an online service if it fails. **Transcribe with OpenAI** is a separate choice that sends that recording to OpenAI. Asking Geni to draft a recap is a separate action. For a long meeting Geni first writes notes about each part and then the recap from all of them. Another question takes the end of a long transcript, and the answer says how much of the beginning it had to leave out.

After you stop, **Write recap** saves your summary and its follow-ups. The follow-ups appear in **Tasks → Suggested**, where you can add them to your tasks.

## Check a calendar through an agent

Open **Calendar → Calendar connections** and choose **Use an agent’s calendar**, or type `/calendar`. Select a CLI profile that has a calendar MCP connection. The first check reads the primary calendar from yesterday through the next seven days. With a Codex subscription, **Check every 30 minutes** keeps it current. The computer has to be awake with its host running.

These events are read-only in Togle. Change them in your calendar. **Remove agent** stops the checks and removes the events. Meetings that you saved, and their notes, stay.

### How service checks work

A check starts the CLI of the chosen profile in the background. Togle sends it a JSON-RPC request with an ID and asks it to use its own MCP connection. `inbox.list` asks for at most five decisions of one service. `calendar.list` asks for at most 32 events in a time range. The instructions ask for reading only and leave out message bodies, contact details, attendees and secrets.

The agent has to answer with one JSON reply that carries the same ID. A reply that is missing, malformed or too large changes nothing in Togle. A partial calendar can add and update events. Only a complete one can remove events. After a temporary error of the service, the next check runs as planned. An invalid reply, a missing sign-in or a different account turns the recurring check off. [Request and reply](../native/host/src/services.rs)

Togle limits what the agent may do [during a check](#background-checks). The connection itself can still allow more, so use read-only access. An agent can overlook something. Check the original service before you act on something urgent.

## Data

Geni keeps its conversation, connections, goals, preferences, skills, checks and activity in encrypted files on the computer where it runs. [How Togle is built](product-architecture.md#where-the-data-is) lists them. Type `/clear` to clear the conversation.

The connection that you chose receives your question and what Geni read to answer it. This can include titles, recent messages, tasks and meeting notes. Check the terms of that service before you use it with company data.

## For developers

[registry.rs](../native/host/src/server/geni_work/registry.rs) lists the operations that Geni can use, and the files beside it check access and prepare reviews. `cargo test --locked -p togle-native-host --features geni-api geni`, run in `native/`, tests them with a pretend model. No test asks a real service.
