# Session formats

The [Chat standard](chat-standard.md) defines the result each adapter must produce. New agents should follow it without adding client-side checks for provider names.

Togle reads native session records on the machine running the agent. The reader turns them into Togle's `LogEntry` and `TaskHistory` types. Local Chat uses those entries. Remote desktop and mobile Chat receive the same Togle session report from the host.

Each provider's TypeScript module sits next to its JSON file and uses the shared record reader. Claude's transcript discovery serves the session list, Chat, model and cost lookups. Desktop and mobile use the same Chat report limits and pagination rules.

- [Claude Code](../src/main/runners/session-formats/claude.json) describes JSONL files, live sessions, message blocks, tool names, usage readings and the appearance of an attached editor. The reader keeps the order of assistant text and tool blocks. It filters helper activity and identifies pictures by record position.
- [Codex](../src/main/runners/session-formats/codex.json) describes threads, turns, Chat items, attachments, usage records and flags that require a human response. Live and saved agent messages share one text reader.
- [Hermes](../src/main/runners/session-formats/hermes.json) describes the session listing, exported messages, tool categories and status prefixes in the window title. A symbol in ordinary output does not change session status.

## Example of a format update

If a provider starts writing visible reply fragments as `{"type":"answer_fragment","payload":{"body":"Done"}}`, update its text block record. In Codex this is `records.contentPart`. Keep the previous field paths and names.

```json
{
  "fields": { "type": "type", "text": ["text", "payload.body"] },
  "values": { "type": { "text": ["text", "output_text", "answer_fragment"] } }
}
```

Only add a name after verifying that it represents public answer text. A reasoning, tool input or internal notification block must never be classified as an answer. The test in `test/session-formats.test.mjs` loads an altered copy of the JSON in memory and reads old and new records in one run.

## Editing rules

When a provider renames a field, keep the Togle field name on the left of `fields` and list the native paths on the right. The reader takes the first available value. Use dot-separated paths for nested data. For example, `"text": ["text", "body.content"]` reads both versions of an answer. In `values`, add new provider event names to the existing Togle category. Tool names can be added to the appropriate group in `tools`.

Keep both native names when an agent update leaves older sessions on disk. Add a directory to `storage.projectDirectories` for Claude or `storage.history` for Codex when the agent moves its session files. Add a fixture for the new format and run `node --test test/session-formats.test.mjs` to check the updated format alongside the earlier one.

The format files ship with the desktop or Linux host build. Updating them on the host applies to every connected Chat client. Reading a new storage or transport protocol, tracking new kinds of state, and validating data before an agent command use the TypeScript readers.
