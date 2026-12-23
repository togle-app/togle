# Session formats

The [Chat standard](chat-standard.md) defines the result each adapter must produce. New agents should follow it without adding client-side checks for provider names.

Togle reads native session records on the machine running the agent. The reader turns them into Togle's `LogEntry` and `TaskHistory` types. Local Chat uses those entries. Remote desktop and mobile Chat receive the same Togle session report from the host.

Each provider's TypeScript module sits next to its JSON file and uses the shared record reader. Claude's transcript discovery serves the session list, Chat, model and cost lookups. Desktop and mobile use the same Chat report limits and pagination rules.

- [Claude Code](../src/main/runners/session-formats/claude.json) describes JSONL files, live sessions, message blocks, tool names, usage readings and the appearance of an attached editor. The reader keeps the order of assistant text and tool blocks. It filters helper activity and identifies pictures by record position.
- [Codex](../src/main/runners/session-formats/codex.json) describes threads, turns, live notifications, Chat items, attachments, usage records and flags that require a human response. Live and saved agent messages share one text reader.
- [Hermes](../src/main/runners/session-formats/hermes.json) describes the session listing, exported messages, tool categories and status prefixes in the window title. A symbol in ordinary output does not change session status.

## Progress and final answers

The host uses [chatHistory](../src/main/runners/history-turns.ts) to separate the current update from durable messages. The native transcript stays intact. Mark an assistant row with `phase: 'progress'` when the provider identifies work in progress. Use `pending` when a later block can still identify a tool call. Ordinary replies retain their original IDs. Live adapters publish a `progress` event for updates and a `message` event for the answer.

| Source | Evidence of progress | Completion |
| --- | --- | --- |
| Codex | The item phase is `commentary`. | `final_answer` carries a reply. Structured questions keep their own request IDs. |
| Claude Code | A tool block or `tool_use` stop reason also covers text delivered in a preceding block. | `end_turn` or a settled text-only response confirms the reply. |
| Hermes | An assistant row includes tool calls or a tool-call finish reason. | The reply comes from a text response after the tools. |
| Added ACP agents | Public message chunks are provisional. A tool call, permission request or new message ID ends an update. | A successfully completed prompt commits its remaining text once. |

Use provider metadata to classify a message. Keep thoughts, unknown block types and terminal output out of the status line. A terminal that supplies no structured messages can still indicate that the task is working or waiting.

## Example of a format update

If a provider starts writing visible reply fragments as `{"type":"answer_fragment","payload":{"body":"Done"}}`, update its text block record. In Codex this is `records.contentPart`. Keep the previous field paths and names.

```json
{
  "fields": { "type": "type", "text": ["text", "payload.body"] },
  "values": { "type": { "text": ["text", "output_text", "answer_fragment"] } }
}
```

Only add a name after verifying that it represents public answer text. A reasoning, tool input or internal notification block must never be classified as an answer. The test in `test/session-formats.test.mjs` loads an altered copy of the JSON in memory and reads old and new records in one run.

### When a live event changes

Suppose Codex renames `item/completed` to `entry/finalized` and moves the item under `payload.row`. Change these three entries in `codex.json` to support both versions.

| Entry | New value |
| --- | --- |
| `notifications.itemCompleted` | `["item/completed", "entry/finalized"]` |
| `records.notification.fields.threadId` | `["threadId", "session.key"]` if the thread identifier moved too |
| `records.turnItem.fields.item` | `["item", "payload.row"]` |

The host decodes the event, looks up its thread, and sends the visible message through the same Chat reader as a saved item. Unknown events and unrecognized live status values leave the current state unchanged. These mappings describe incoming events only. Request handling, authorization and sending commands stay in TypeScript.

## Editing rules

When a provider renames a field, keep the Togle field name on the left of `fields` and list the native paths on the right. The reader takes the first available value. Use dot-separated paths for nested data. For example, `"text": ["text", "body.content"]` reads both versions of an answer. In `values`, add new provider event names to the existing Togle category. Tool names can be added to the appropriate group in `tools`.

Keep both native names when an agent update leaves older sessions on disk. Add a directory to `storage.projectDirectories` for Claude or `storage.history` for Codex when the agent moves its session files. Add a fixture for the new format. Run `npm run test:adapters` from the repository root to check field paths, aliases, both generations of records and the result delivered to both clients.

The format files ship with the desktop or Linux host build. Updating them on the host applies to every connected Chat client. Reading a new storage or transport protocol, tracking new kinds of state, and validating data before an agent command use the TypeScript readers.
