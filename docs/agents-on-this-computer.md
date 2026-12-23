# Coding agents on this computer

Togle starts the agent programs that you installed and shows their own terminals. Claude Code, Codex and Hermes also have a Chat view of the same conversation. [Development](development.md#working-with-an-agent-and-its-terminals) has more about groups, paired computers and the phone.

## Start and open an agent

Choose **Agents → New task**, then choose the computer, CLI profile and project. Togle starts the installed CLI in the agent terminal. Each item keeps one agent session. Its Chat, task links and request notices all point to that session. Use **New session** to open a CLI without a task. When no agent is installed, Agents shows the install command of each maker. **New session** can also install Claude Code or Codex for you.

Select an agent in **Agents** or a task in **Tasks** and start typing. Its terminal opens with the keyboard. If the agent has stopped, Togle continues its saved conversation first. A finished task with a stopped agent shows the conversation and starts nothing. The speech bubble above a task switches between the terminal and the conversation. Each task keeps your choice while the window is open. After a restart, **Agents** opens the terminal you used last.

**Working**, **Waiting** and **Idle** come from the agent itself where it reports them. Claude Code writes down whether it is busy, idle or waiting. Codex records the start and end of each turn. Togle reads the terminal screen for Codex approvals and for everything Hermes does. A row in **Agents** moves when its agent starts, asks, finishes or stops. Typing and reading leave the order alone.

## Terminals

Split any terminal on the desktop or choose **Add terminal** on the phone to open a regular shell in the project. You can have up to five extra shells. Closing a shell leaves the agent and its other shells running. **Stop agent → Finish session** ends the agent at an idle prompt. A surviving shell stays usable under the same item. The saved conversation stays available even if you close the last shell.

Choose the terminal colors and text size in **Settings → Appearance** or in the menu of a terminal. Togle, GitHub, Solarized, Catppuccin and Gruvbox each have a light and a dark version, and the window's theme decides which one you see. **Ctrl** with **+**, **−** or **0** changes the text size, and so does **Ctrl** with the mouse wheel. The wheel scrolls three rows per notch. Some programs handle the wheel themselves. Hold **Shift** there to scroll through the saved lines.

In a terminal on a paired computer, letters show as you type them, before that computer answers. This works at a shell prompt and in the message box of an agent. In a menu, a password prompt or an editor such as vim, a letter shows once the other computer has drawn it. Each new screen arrives as soon as its program draws it. An older version of Togle on the other computer sends its screens more slowly.

## Accounts

A profile is one account of an agent, with a name such as Work or Personal. Each profile keeps its own sign-in and settings, and the CLI stores the credentials on the computer where it runs. Codex signs in through the browser or with a device code. Claude Code and Hermes sign in from their own terminals. If a different account signs in to a profile, Togle can turn off **Continue** for its earlier conversations.

**Agent usage** in Agents lists the profiles of this computer with their limits and reset times, as far as the agent reports them. A paired computer shows its usage too when its owner shares it.

## Questions and approvals

Answer a question in the terminal of the agent, or in Chat when the choices show there. A permission request from Claude Code, Codex or Hermes shows the whole command or the files.

- **Approve once** allows the action shown. **Deny** turns it down. The first answer counts, wherever you give it.
- **Always allow…** appears on this computer when the agent offers to remember the choice. It says how far the choice reaches.
- A command that can do harm has a red mark and the reason, for example that it deletes files for good. The mark is a hint. Read the command before you approve it.
- **YOLO off** opens the switch for one session. With YOLO on, Togle approves eligible commands, file access and connector calls, including requests that wait already. You still handle sign-ins, questions and prompts that need a person.
- Trust prompts for a new folder are answered in the terminal.

Each agent follows its own permission settings, as in your own terminal. An agent that never asks also shows no requests in Togle. On Windows and Linux a notification says that an agent needs you. It leaves out the task and the command.

## Replies

Type in Chat and press Enter. Togle types the message into the agent's own prompt. While the agent works, a text message goes in at once if the CLI takes words then. Otherwise it waits above the reply box. There you can edit or remove it, choose **Send now**, or **Interrupt and send**. If you stop the agent, waiting messages stay until you go on.

Attach a PNG or JPEG picture in Chat. **New task** takes up to eight files and gives the agent their paths.

Ticks show how far a message got. One tick means that it went to the agent. Two gray ticks mean that it waits in the agent's own queue. Two colored ticks mean that the agent's record shows it. If Togle can't tell, it says **Delivery unconfirmed** and sends nothing again. [Chat standard](chat-standard.md)

## Conversations from outside Togle

**Agents** also lists conversations of Claude Code, Codex and Hermes that you started in another terminal or app. You can read them here. [Session formats](session-formats.md) lists the files that Togle reads.

- **Continue here** opens a conversation that no program has open.
- **Take over** ends a Claude Code that runs in another terminal and opens the same conversation in Togle. A turn that runs at that moment ends with it, so Togle asks first.
- A conversation that runs in its own app window stays there.
- A Claude Code background job opens its screen in Togle.

**Hand back** lets an external terminal type in the same live agent session. Choose **Copy command** and run the command on the computer of the agent. Press **Ctrl+]** there to release input. A Dev window update keeps the host and terminals running.

A conversation runs in one program at a time. The host keeps commands such as `/resume` and `/exit` from replacing the conversation of an open item.

## Other agents

Togle also starts these programs when they are installed: Gemini CLI, goose, OpenCode, GitHub Copilot, Qwen Code, Cursor, Aider and Grok. They run in a terminal without Chat, approvals or usage. You answer them there.

To add another one, open **Settings → Agents → Add another agent**, then choose **Add by command…** and enter its name and command. Put `{task}` where the words of the task belong, as in `aider --message {task}`. Togle passes them as one argument. Without `{task}`, the words wait above the terminal until you choose **Type them in**. You can add up to 60 programs. The list is in `agent-programs.json` in the Native Dev data folder.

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

The first word can be `claude`, `codex` or `hermes`. Write `--` before a task that starts with one of these words. `--title` gives the task a name. The command needs a running host. It works on a server without a window, where every task needs its words in the command. It exits with 0 when it worked, 1 when Togle could not do it, and 2 when it did not understand the command.
