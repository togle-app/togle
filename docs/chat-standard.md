# Togle Chat

A person should be able to open a conversation on another device, see where work is happening, read the latest reply, and know whether they need to act. The agent and its terminal can change without changing those expectations.

## What belongs in Chat

The host reads the records of the agent. Its [session readers](session-formats.md) turn them into messages and counts. The desktop and the phone get the same report from that host. A client never reads the terminal of another device to show Chat.

| In the agent's records | What the person sees | Rule |
| --- | --- | --- |
| A message, answer or picture from a person | A card with its time, quote, pictures and delivery state | Keep a picture even when it has no caption. Keep two identical messages if the person sent two. |
| A progress update | One live line below the conversation | Replace it in place. Remove it when the turn finishes, fails or stops. |
| The final reply | Readable text with formatting, links and code | Keep the end of a long reply. Show an ellipsis where text is left out. |
| Commands, file activity, searches and tool calls | A count for each kind of step | The content of a step stays on the host. A count never acts as a reply or question. |
| A live approval or question | The current decision and the choices this device may use | Only the live request can be answered. Text in a transcript, a screenshot, a tool result or an earlier question cannot authorize anything. |
| An internal record or helper thread | Nothing | Unknown blocks stay out of Chat. |

A remote approval shows the device, the folder, the complete command or files, and any warning together. A request from a connected app names its tool and shows everything it sends. The host offers a request to another device only when that device can show all of it. Requests with hidden characters, credentials, a folder outside the shared project or an unknown tool are approved on the host. For a command, the host tells the other device why, without the command itself. That device then offers **Open session**, if it has Terminal access, and **Refuse**. In a command, the sign that turns a symbol into an emoji counts as hidden. A question may hold emoji.

The session on the host always takes a decision. It shows the whole text and puts a code in place of each character that nobody can see, with a warning above.

**Approve once** and **Deny** carry a token for this request on this device. If the request or the access changes, the host refuses the decision. Show a confirmation only after the host replies.

The host sends the live line with the newest page of a conversation. Older pages never carry it. It has no copy or quote controls, receipt or notification. Show it as plain text and respect reduced motion. Keep live questions, approvals and counts available beside it.

Preserve the order of the agent's records. A timestamp helps a person place a message, but cannot reliably sort a turn or identify repeated replies. Follow the newest turn when Chat opens. Keep the reader's place while they read older messages.

A report brings only the newest messages. Earlier ones that the person asked for stay above them until a message is missing in between. The desktop and the phone share this rule in [chat.rs](../native/session/src/chat.rs). A change of conversation resets the page.

### Copy, quotes and links

**Message options** offers **Copy** and, for a person who can reply, **Quote**. A question with answer buttons has no such menu. Copy keeps the original Markdown. A quote holds up to 500 characters of the visible words and never a hidden link address.

A web link first shows its address with **Open link**, **Copy link** and **Cancel**. Reading never fetches images or opens links. Local paths, addresses with a user name or password, and schemes other than HTTP and HTTPS stay plain text.

## Reading a task

**Tasks** lists saved work. A linked task opens its conversation with the task name, status, device and account. **Open agent** goes to that session's terminal in **Sessions**, where model, usage, limits and session controls belong. **Open task** returns to the linked task. Keep the draft and reading position when switching tabs.

The desktop and the phone draw Chat from the same [shared UI](../native/terminal/src/ui).

- **Location.** Put the device and account in the header when they fit, or below the title on a narrow screen. Keep **Open agent** and the completion control in reach.
- **Messages.** A short, delivered opening request in plain text can become the brief under the title. Show it once. Keep formatting, attachments, quotes, pending messages and follow-ups in the conversation. On the page of a task, the person's messages are on the right and the replies on the left. Keep earlier steps collapsed until the person opens them.
- **Reply actions.** Show a quote as a removable excerpt by the draft. Keep it with that session while the message waits. Send it separately from the reply, so it uses none of the 4,000 characters. A view-only reader can copy but cannot send or queue a reply.
- **Reading.** Use the body typeface for conversation text and monospace for code. Limit the width of prose on a large desktop. Let code, tables and pictures use the available pane. Keep step counts quieter than replies.
- **Feedback.** Update a single live line near the latest reply. Honor reduced motion and pair every state color with a label. A clock tick should never start a network read.
- **Access.** When replies are off, give the person the name of the computer and the path to change access when known. Keep the selected host through disconnects. Show the last confirmed setting and disable changes until the host can confirm them.

**Ready for review** means the agent has finished its turn. Only the person completes the task, with **Mark as done**. The session in **Sessions** keeps its own status.

| Agent status | Meaning |
| --- | --- |
| Waiting for you | A person has to decide or answer. Bring the question and permitted actions into view. |
| Working | The agent is handling a turn. Show motion only while that status is current and motion is enabled. |
| Background | The turn is over, but a command that it started still runs. Exclude these sessions from the Waiting and Working counts. |
| Idle | The conversation is at rest. |
| Stopped | The program ended. Offer **Continue** if the host can open the saved conversation again. |
| Offline | Keep the last conversation readable. Stop live indicators, cancel open confirmations and hide approval actions. Exclude the host from the Working and Waiting counts until it reconnects. |

## Sending a reply

1. Show the outgoing message immediately. Keep unsent text separate for each host and session.
2. Tell a reply that is saved on this device from one that the host has queued. Neither implies that the agent has read it.
3. Show a clock while Togle holds the message and one tick when it is on its way into the agent's terminal. Two gray ticks mean that it waits in the agent's own queue. Two colored ticks mean that the agent's record shows it. An acknowledgement from the relay proves none of these.
4. Settle each sent card with its own new record. One record settles at most one card.
5. If nobody knows whether a message arrived, show **Delivery unconfirmed**, guide the person to the draft in the terminal and send nothing again. **Dismiss** removes the notice.

Claude Code, Codex and Hermes each run in their own master terminal. Chat types into the same CLI after the host has checked its identity, its current screen and an empty prompt. A message can also go in while the agent works, if the CLI takes words then. Otherwise it waits in Togle's queue. The host reads the CLI's own records to confirm delivery and show replies. Opening Chat never starts a second agent.

## Access

The host checks every action against the requesting device. A view-only device may read shared history. Terminal input and YOLO each need their own grant from the host. A visible YOLO status, a reply box or another device's grant gives no such permission.

When an agent needs input, keep the unsent draft and show the pending decision in its place. A prompt without a structured answer points to the agent's screen. After another client answers, discard the old request, including during a reconnect.

Send only the visible page, counts and picture references. Fetch pictures on demand. Keep the last confirmed page during a reconnect and request a fresh one when the conversation no longer matches. Stop following a hidden conversation. Never replay a long terminal backlog to rebuild Chat.

## Checks after a change

Run these tests from `native/`.

```sh
cargo test --locked -p togle-session
cargo test --locked -p togle-native-host cli::
cargo test --locked -p togle-native-terminal chat
```

Then try both apps with delayed receipts, repeated text, a picture without a caption, a long answer, earlier pages and a host that changes access while a request is pending. An unsupported action must stay unavailable, and an old report must not trigger an approval.
