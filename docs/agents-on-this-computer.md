# Coding agents on this computer

Togle starts the agent programs that you installed and shows their own terminals. Claude Code, Codex, Hermes, Grok and Antigravity CLI also have a Chat view of the same conversation. [Togle across your devices](reach.md) explains the sessions of other computers and the phone.

## Start and open an agent

Choose **New task** in **Tasks** or in the menu of a group in **Sessions**, then choose the computer, CLI profile and project. Togle starts the installed CLI in the agent terminal. Each item keeps one agent session. Its Chat, task links and request notices all point to that session. Use **New session** to open a CLI without a task, a plain terminal or a Geni session. On the phone, **New session** starts an agent or a terminal on a paired computer, and **Title** gives it a name. When no agent is installed, Togle shows the install command of each maker. **New session** can also install Claude Code or Codex for you.

Select an agent in **Sessions** or a task in **Tasks** and start typing. Its terminal opens with the keyboard. If the agent has stopped, Togle continues its saved conversation first. A finished task with a stopped agent shows the conversation and starts nothing. **Open task** shows the conversation of a linked task, and **Open agent** returns to the terminal. On the phone, **Chat** and **Open terminal** do the same. A Geni session has **Chat** and **Terminal** at its top. **Open task shortcuts in** under **Settings → Tasks & terminal** sets the view that the task shortcuts open.

**Working**, **Waiting** and **Idle** come from the agent itself where it reports them. Claude Code writes down whether it is busy, idle or waiting. Codex records the start and end of each turn. Togle reads the terminal screen for Codex approvals and for everything Hermes does. A row in **Sessions** moves when its agent starts, asks, finishes or stops. Typing and reading leave the order alone.

## Groups

**Sessions** groups the agents by computer and project. Drag a session onto a group or choose **Move to group**. This changes only the list: the session keeps its folder, its conversation and its shells. **Original group** takes it back. Choose **New group** for a group of your own. When you remove a group, its sessions return to their projects.

## Terminals

Split any terminal on the desktop or choose **New shell tab** on the phone to open a regular shell in the project. You can have up to five extra shells. Closing a shell leaves the agent and its other shells running. **Stop agent → Finish session** ends the agent at an idle prompt. A surviving shell stays usable under the same item. The saved conversation stays available even if you close the last shell.

**Ask Codex** under a shell carries the name of the session’s own agent. It opens the last command and its output in a dialog. Togle removes terminal codes and invisible characters, and marks where a long output is cut. Read the text before you send it, because Togle doesn’t check it for passwords or keys. You can edit it, keep it as a draft or send it. **Cancel** leaves your earlier draft as it was. A session without an agent says that it needs one.

This also works in the shells of a paired computer, and the output goes to the agent on that computer. On the phone the button stands below the terminal. There the output goes below the words in your reply, and you read and send it in the conversation.

When a command finds its port taken and a program really listens there, the terminal names that program and the next free port. **Use port 3001** puts the changed command into the prompt, and you press Enter to start it. The first program keeps running. If Togle doesn’t know how to give the command another port, it only names the free one. For a shell of a paired computer, that computer looks up the port and types the command, also when you use the phone.

A paired computer with an older version of Togle doesn’t offer the button or the free port.

Choose the terminal colors and text size in **Settings → Tasks & terminal** or in the menu of a terminal. Togle, GitHub, Solarized, Catppuccin and Gruvbox each have a light and a dark version, and the window's theme decides which one you see. **Ctrl** (on a Mac **Cmd**) with **+**, **−** or **0** changes the text size, and so does the mouse wheel with the same key. The wheel scrolls three rows per notch. Some programs handle the wheel themselves. Hold **Shift** there to scroll through the saved lines.

In a terminal on a paired computer, letters show as you type them, before that computer answers. This works at a shell prompt and in the message box of an agent, also when a command or a message needs several rows. A message leaves its box as soon as you press Enter. At a new shell prompt the first letter waits for the other computer, because it could belong to a password. In a menu, a password prompt or an editor such as vim, every letter shows once the other computer has drawn it. Each new screen arrives as soon as its program draws it. An older version of Togle on the other computer sends its screens more slowly.

## Accounts

A profile is one account of an agent, with a name such as Work or Personal. Add and rename profiles in **Settings → Agent profiles**, and choose there which one new sessions use. Each profile keeps its own sign-in and settings, and the CLI stores the credentials on the computer where it runs. Codex signs in through the browser or with a device code. Claude Code and Hermes sign in from their own terminals. If a different account signs in to a profile, Togle can turn off **Continue** for its earlier conversations.

**Agent usage** in **Devices** lists the profiles of this computer with their limits and reset times, as far as the agent reports them. A paired computer shows its usage too when **Share agent usage** is on for this one. **Keep in reserve** under **Settings → Usage & reserve** sets the share of a plan that automatic work leaves alone, at least 10%.

## Questions and approvals

Answer a question in the terminal of the agent, or in Chat when the choices show there. A permission request from Claude Code, Codex or Hermes shows the whole command or the files.

- **Approve once** allows the action shown. **Deny** turns it down. The first answer counts, wherever you give it.
- A button that starts with **Always allow** appears on this computer when the agent offers to remember the choice. It says how far the choice reaches.
- A command that can do harm has a red mark and the reason, for example that it deletes files for good. The mark is a hint. Read the command before you approve it.
- A command can hold characters that nobody can see. The session warns you and shows the code of each one, such as `[U+202E right-to-left override]`. You can still approve or deny it there.
- **Today** offers **Approve** only when it shows the whole command, the files and the folder. Otherwise it says why and offers **Open session** and **Refuse**.
- **YOLO off** opens the switch for one session. With YOLO on, Togle approves eligible commands, file access and connector calls, including requests that wait already. Later commands run without being shown to you first. You still handle sign-ins, questions and prompts that need a person.
- Trust prompts for a new folder are answered in the terminal.

Each agent follows its own permission settings, as in your own terminal. An agent that never asks also shows no requests in Togle. On Windows and Linux a notification says that an agent needs you. It leaves out the task and the command.

## Replies

Type in Chat and press Enter. Togle types the message into the agent's own prompt. While the agent works, a text message goes in at once if the CLI takes words then. Otherwise it waits above the reply box. There you can edit or remove it, choose **Send now**, or **Interrupt and send**. If you stop the agent, waiting messages stay until you go on.

Attach a PNG or JPEG picture in Chat. **New task** takes up to eight files and gives the agent their paths.

Ticks show how far a message got. One tick means that it went to the agent. Two gray ticks mean that it waits in the agent's own queue. Two colored ticks mean that the agent's record shows it. If Togle can't tell, it says **Delivery unconfirmed** and sends nothing again. [Chat standard](chat-standard.md)

## Conversations from outside Togle

**Sessions** also lists conversations of Claude Code, Codex and Hermes that you started in another terminal or app. You can read them here. [Session formats](session-formats.md) lists the files that Togle reads.

- **Continue here** opens a conversation that no program has open.
- **Take over** ends a Claude Code that runs in another terminal and opens the same conversation in Togle. A turn that runs at that moment ends with it, so Togle asks first.
- A conversation that runs in its own app window stays there.
- A Claude Code background job opens its screen in Togle.

**Manage session → Hand back** lets an external terminal type in the same live agent session. Choose **Copy command** and run the command on the computer of the agent. Press **Ctrl+]** there to release input.

A conversation runs in one program at a time. The host keeps commands such as `/resume` and `/exit` from replacing the conversation of an open item.

## Other agents

For Grok and Antigravity CLI, start a session in Togle to get Chat. After the agent saves its conversation, **Continue** can reopen it in the original folder with the original profile. Sessions you started elsewhere stay in the agent's own history.

Togle starts Grok with its full-screen editor so Chat can tell when it can send a message. This leaves your standalone Grok settings unchanged. Grok may put your message back in the editor after **Stop**. Send or clear that draft in **Terminal** before sending another message from Chat. A suggested follow-up can stay on screen.

Install `grok` or `agy` on the computer where you want to run it. Antigravity CLI uses the account on that computer. Grok supports separate profiles and shows usage when its session records include it. Both agents handle sign-in, folder trust and approvals in **Terminal**. Togle keeps YOLO off for both and leaves them out of scheduled jobs and unattended checks.

Togle also starts these programs when they are installed: Gemini CLI, goose, OpenCode, GitHub Copilot, Qwen Code, Cursor and Aider. They run in a terminal without Chat, approvals or usage. You answer them there.

To add another one, open **Settings → Agent profiles → Add agent profile**. Choose **Custom CLI** as the account, then enter a name and the launch command. Put `{task}` where the words of the task belong, as in `aider --message {task}`. Togle passes them as one argument. Without `{task}`, the words wait above the terminal until you choose **Type them in**. You can add up to 60 programs. The list is in `agent-programs.json` in the Native Dev data folder.

## Tools for agents

Togle gives Claude Code and Codex messaging and teamwork tools when it starts them. The command behind them is `togle mcp`. You don’t install it or change the settings of the CLI.

On supported versions, a new session and one you **Continue** can pick up work as soon as the agent is idle. You can leave the terminal in the background. You don’t have to send a first message or ask the agent to check its mailbox. To hold automatic turns for one agent, open **Agent messages → Pause automatic pickup**. Its messages stay saved. **Resume automatic pickup** works without restarting a connected listener. A team edit leaves the pause in place.

| Tool | What the agent can do with it |
| --- | --- |
| `list_sessions` | Find ordinary agents across projects, profiles and paired computers. Use the session ID to distinguish names. Check `can_reply` for message tools and `can_read_progress` for shared chat. The `mailbox_only` field means a tool delivers the message. The `automatic_pickup` field says whether the host has an idle signal available. A missing field means unknown. |
| `read_progress` | Read a report and recent chat where progress is shared. This tool excludes the terminal, files and commands. |
| `send_message` | Send a request to one session. Reuse the message ID for a retry of the same request. |
| `reply` | Answer a message that reached this session |
| `check_messages` | Check receipts and collect new messages from the session’s mailbox. Keep the returned cursor for the next call. Only `new` entries contain fresh requests. `unconfirmed` entries identify earlier delivery attempts that need checking. |

Messaging works without a grant for each agent. **Agent messages → Progress sharing** is for optional access to recent chat. The **Agent messaging** switch under **Settings → Tasks & terminal → Sessions** controls the tools for new sessions. Existing agents keep their tools until they restart. [Let two sessions work together](geni.md#let-two-sessions-work-together)

## Tasks as a text file

The checklist is also a Markdown file, `to-do.md`, in the Native Dev data folder. You can change it in any editor.

```
# To do

- [ ] Review the onboarding copy <!-- togle:id=… -->
- [x] Send the invoice <!-- togle:id=… -->
```

A new line that starts with `- [ ]` becomes a task. The comment at the end of a line names its task, so leave it in place. Other lines stay as they are. Togle compares the file with **Tasks** once a second and carries each change over.

## The `togle` command

The host puts a `togle` command into the folder `bin` of the Native Dev data folder. Add that folder to your PATH to use the command from any terminal.

```sh
togle run claude                               # opens the task box with Claude Code and this folder
togle run codex --folder ./api "Add a status column to the orders table"
togle run "Fix the failing login test"         # Claude Code in the current folder
echo "Review the onboarding copy" | togle run  # piped text is the task
togle tasks                                    # lists the tasks, waiting ones first
```

The first word can be `claude`, `codex`, `hermes`, `grok` or `agy`. Write `--` before a task that starts with one of these words. `--title` gives the task a name. The command needs a running host. It works on a server without a window, where every task needs its words in the command. It exits with 0 when it worked, 1 when Togle could not do it, and 2 when it did not understand the command.
