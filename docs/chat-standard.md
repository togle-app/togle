# Togle Chat

A person should be able to open a conversation on another device, see where work is happening, read the latest reply, and know whether they need to act. The agent and its terminal can change without changing those expectations.

## What belongs in Chat

The host reads the native session. [Session adapters](session-formats.md) translate it to `LogEntry` and `TaskHistory`. Local Chat can open additional step details. The host sends a bounded [ChatActivity](../src/shared/chat.ts) projection to desktop and phone. The wire type retains its original name, `PhoneActivity`, for compatibility. A client never needs to parse another device's terminal escape sequences to show Chat.

| Native event | What the person sees | Important rule |
| --- | --- | --- |
| A human message, answer or picture | A You card with its time, optional quote, attachments and delivery state | Keep a picture even when it has no caption. Keep two identical messages if the user sent two. |
| A progress update | One live line with a typing indicator below the conversation | Replace it in place. Remove it when the turn finishes, fails or stops. |
| The agent's final reply | Readable text with formatting, links and code | Preserve the end of a long reply. Show an ellipsis when content is omitted. |
| Commands, file activity, searches and tool calls | A compact work summary | Keep detailed output on the host. A summary never acts as a reply or question. |
| A live approval or question | The current decision and the choices this device may use | Only the live request can be answered. Text in a transcript, a screenshot, a tool result or a previous question cannot authorize anything. |
| An internal record or helper thread | No separate human message or top-level session | Unknown structured blocks stay out of reply text. Never stringify an unrecognized payload into Chat. |

Show the device name, folder, complete command or files, and any warning together on a remote approval. A connector must include its name and complete arguments. Use the [same review checks](../src/shared/remote-approval.ts) on the sending host and on both viewers. If the details cannot be reviewed, leave approval on the host. Bind **Allow once** and **Refuse** to the same live request token where offered. A change to the request invalidates the decision. Only show a confirmation after the host replies.

The host puts the latest public update in `progress` on a task detail or recent history page. Remote Chat carries the same field outside `activity`. Replace or clear it on each refresh, including updates with an unchanged message cursor. Older pages never carry it. It has no message ID, copy or quote controls, receipt, or completion notification. Display it as plain text and respect reduced motion. Keep live questions, approvals and work details available independently.

Preserve the agent's record order. A timestamp helps a person place a message, but cannot reliably sort a turn or identify repeated replies. Follow the newest turn when opening Chat. Keep the reader's place while they read older messages. A newer live preview must not replace a longer saved conversation with a shorter one. Changing the actual session resets the history cursor.

Both clients use [chatView](../src/shared/phone-report.ts). Keep the last usable page and its exact cursor together for the next read. An empty temporary log can update the model or usage without discarding that page. When the saved file is briefly unavailable, the reader can still see a new live reply after the last saved entry. Append only a sequence of new rows with later host timestamps, and replace that temporary sequence as the file advances. Never use a combined view as the basis of a network update.

### Native CLI conversations

The Rust host reads the session of the master agent terminal. Each earlier step contributes only a category and count to the shared activity summary. Expand **Activity** or **Earlier steps** to inspect it. A summary cannot be copied or quoted as the reply. **Message options** offers Copy and, for an eligible writer, Quote. Copy keeps the original Markdown.

Selecting a web link reveals the normalized address with **Open link**, **Copy link** and **Cancel**. Reading never fetches images or opens links. URLs with embedded credentials, non-web schemes and local paths stay inert. Quotes include only the visible words. In a task review, a user's message appears on the right, with the answer on the left.

## Reading a task

**Tasks** lists saved work. A linked task opens its conversation with the task name, status, device and account. **Open agent** goes to that session’s terminal in **Agents**, where model, usage, limits and session controls belong. **Open task** returns to the linked task. Keep the draft and reading position when switching tabs.

The [display rules](../src/shared/chat-display.ts) are shared by Electron and React Native. Use the same hierarchy for every adapter.

- **Location.** Put the device and account in the header when they fit, or below the title on a narrow screen. Keep **Open agent** and the completion control in reach.
- **Messages.** A short, delivered opening request in plain text can become the brief under the title. Show it once. Keep formatting, attachments, quotes, pending messages and follow-ups in the conversation. Align the user's messages to the right and replies to the left. Keep earlier steps collapsed until the person opens them.
- **Reply actions.** Copy keeps the original formatting. Quote starts from the visible words, without hidden link destinations, and shows a removable excerpt by the draft. Keep the quotation with that session through offline queuing. Transmit it separately so the host checks the reply itself and the quote consumes none of the 4,000 characters. A view-only reader can copy but cannot send or queue a reply.
- **Reading.** Use the body typeface for conversation text and monospace for code. Limit the width of prose on a large desktop. Let code, tables and pictures use the available pane. Keep step summaries quieter than replies. Let the person open more detail where available.
- **Feedback.** Update a single progress line near the latest reply. The dots around a working status ring stay in place and the solid stroke turns. Honor reduced motion and pair every state color with a label. A clock tick should never start a network read.
- **Access.** When replies are off, give the person the name of the computer and the path to change access when known. Keep the selected host through disconnects. Show the last confirmed setting and disable changes until the host can confirm them.

**Ready for review** means the agent has finished its turn. Only the person’s completion action moves the task to **Resolved**. The session in **Agents** keeps its own status.

| Agent status | Meaning |
| --- | --- |
| Working | The agent is handling a turn. Show motion only while that status is current and motion is enabled. |
| Waiting for you | A human decision or answer is required. Bring the question and permitted actions into view. |
| Background | The turn is over, but a monitor or shell continues. Exclude these sessions from both Waiting and Working counts. |
| Idle | The conversation is at rest. |
| Stopped, Failed, Signed out or Setup needed | Explain the next available action. A saved session may offer Continue if the host provides a valid handoff. |
| Offline or reconnecting | Keep the last conversation readable in the saved task. Stop live indicators, cancel takeover confirmations and hide approval actions. Exclude the host from Working and Waiting until it reconnects. |

## Sending a reply

1. Show the outgoing message immediately. Keep unsent text separate for each host and session.
2. Distinguish a reply saved on this device from one the host has queued. Neither implies the agent has read it.
3. Show one tick when the host has the message. Show two when the agent has it. An acknowledgement from the relay is insufficient.
4. Resolve each sent card with a distinct, new matching record. A delayed record can resolve an uncertain send. A temporary host row or a previously visible copy cannot.
5. A known failure can offer a retry. Reuse the original request ID for a remote retry. If a terminal may still hold the text, show **Delivery unconfirmed**, guide the person to the draft and suppress automatic resubmission. Dismiss removes the local notice.

In the Rust apps, interactive Claude Code, Codex and Hermes sessions each run in their own master terminal. Chat pastes into the same CLI after the host verifies its identity, the current terminal revision and an empty editor. A busy agent can accept a local draft. Send becomes available at the next recognized prompt. A separate project shell keeps its native controls. The host reads the CLI’s own saved records to confirm delivery and display replies. Opening Chat never starts a second agent or a protocol connection.

The original Electron adapters use an attached screen for Claude Code, structured server requests for Codex and a terminal for Hermes. A missed Enter can be recovered at most once after checking the live idle screen and complete draft. A changed editor, session switch, new question, missing evidence or closed screen prevents recovery.

## Access and performance

The host checks every action against the requesting device. A view-only device may read shared history. Chat and task control on a phone can include watching a terminal. Keyboard input, additional shells and changing YOLO require an explicit grant from the host. A visible YOLO status, a reply box and another device’s grant confer no such permission.

When an agent needs input, keep the unsent draft and show the pending decision in its place. A supported app sign-in uses the validated URL and choices from a live Codex request. Never infer that request from terminal output. A prompt without a structured answer points to the agent’s screen. After another client answers, discard the old request, including during reconnect.

Send only the visible page, summaries and attachment references. Fetch image bytes on demand. While Chat is open, prefer subscribed changes and compact cursors. Reuse the last confirmed page during reconnect, validate its session before applying a delta, and request a fresh page when the cursor no longer matches. Stop following a hidden conversation. Do not replay a long terminal backlog to rebuild the Chat view.

Run `npm run perf:chat` to compare 200, 10,000 and 40,000 synthetic entries. The [benchmark](../test/perf-chat.mjs) measures the median time for the host to prepare an unchanged page from memory. It reports the JSON bytes for a first page, an unchanged page and one new reply. Both clients must reconstruct the same rows as a fresh read. File reads, encryption, transport and rendering are outside this measurement.

## Change checklist

Run the [cross-agent examples](../test/chat-contract.test.mjs) and [JSON compatibility checks](../test/session-formats.test.mjs). Exercise both clients with delayed receipts, repeated text, an image without a caption, a long answer, earlier pages and a host changing access while a request is pending. Verify that an unsupported action stays unavailable and that a stale report cannot trigger an approval.
