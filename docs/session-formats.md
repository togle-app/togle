# Session formats

Togle reads native session records on the machine running the agent. The reader turns them into Togle's `LogEntry` and `TaskHistory` types. Local Chat uses those entries. Remote desktop and mobile Chat receive the same Togle session report from the host.

Each provider's TypeScript module sits next to its JSON file and uses the shared record reader. Claude's transcript discovery serves the session list, Chat, model and cost lookups. Desktop and mobile use the same Chat report limits and pagination rules.

- [Claude Code](../src/main/runners/session-formats/claude.json) describes its JSONL files, live session records, message blocks, tool names, and usage readings.
- [Codex](../src/main/runners/session-formats/codex.json) describes its saved thread and turn replies, live Chat items, attachments, and on-disk usage records.
- [Hermes](../src/main/runners/session-formats/hermes.json) describes its session listing, exported messages, and the tools shown in Chat.

When a provider renames a field, keep the Togle field name on the left of `fields` and list the native paths on the right. The reader takes the first available value. Use dot-separated paths for nested data. For example, `"text": ["text", "body.content"]` reads both versions of an answer. In `values`, add new provider event names to the existing Togle category. Tool names can be added to the appropriate group in `tools`.

Keep both native names when an agent update leaves older sessions on disk. Add a directory to `storage.projectDirectories` for Claude or `storage.history` for Codex when the agent moves its session files. Add a fixture for the new format and run `node --test test/session-formats.test.mjs` to check the updated format alongside the earlier one.

The format files ship with the desktop or Linux host build. Updating them on the host applies to every connected Chat client. Reading a new storage or transport protocol, tracking new kinds of state, and validating data before an agent command use the TypeScript readers.
