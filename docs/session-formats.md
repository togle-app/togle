# Session formats

The [Chat standard](chat-standard.md) says what a person sees in Chat. This page lists the records that the Rust host reads to show it.

Claude Code, Codex, Hermes, Grok and Antigravity CLI keep their own records on the computer where they run. The host only reads them. A paired computer or phone gets the result from that host and never opens an agent's files.

## Where the records are

The paths start in the home folder of the agent account.

| Agent | Conversations | Names | Programs that run now |
| --- | --- | --- | --- |
| Claude Code | `projects/<project>/<id>.jsonl` | In the conversation file | `sessions/<process>.json`, one note per program |
| Codex | `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl` | `session_index.jsonl` | `thread-writer-locks/<id>.lock`, held by the program |
| Hermes | Tables `sessions` and `messages` in `state.db` | Column `title` | A session without an end that changed in the last minute |
| Grok | `sessions/<project>/<id>/updates.jsonl` | `summary.json` in the session folder | Togle passes the session ID at launch |
| Antigravity CLI | `conversations/<id>.db` | `conversation_summaries.db` | The program holds `presence/<id>.lock` |

Grok and Antigravity CLI only show conversations started in Togle. Grok's summary must match the project and session ID. Antigravity's top-level workspace, active conversation and trajectory ID must agree.

macOS has no list of locks, so Togle can't see there whether Codex has a conversation open. It checks the conversation file when someone presses **Continue**.

**Sessions** lists the newest 400 conversations of each account that a person had. It leaves out scripts such as `claude -p`, helper agents and the runs of a Hermes schedule.

Other agent programs have no reader. They run in a terminal without Chat.

## From a record to Chat

The host reads whole lines only and remembers how far it got. Before it shows anything, it checks that the record belongs to the expected conversation. It skips a line of more than 2 MiB, except for a Codex message with pasted pictures.

| Agent | A message from a person | Progress | The answer |
| --- | --- | --- | --- |
| Claude Code | `user` records and `queued_command` attachments | An `assistant` record with a tool call, or with the stop reason `tool_use` or `pause_turn` | An `assistant` record with the stop reason `end_turn` or `stop_sequence` |
| Codex | `user_message`, or a completed `UserMessage` item in a paginated history | The phase `commentary` or `progress` | The phase `final_answer`. Earlier versions write no phase. |
| Hermes | `user` rows | An `assistant` row with tool calls, or with the finish reason `tool_calls`, `function_call` or `progress` | Any other `assistant` row |
| Grok | `user_message_chunk` | Public `agent_message_chunk` text | The accumulated reply at `turn_completed` |
| Antigravity CLI | Completed user step (14) | A generating step stays pending | Completed public reply step (15) |

- Claude Code can write its words before the tool call or the stop reason. Until one of them arrives, Togle shows the words as the live line.
- Codex commentary that holds questions counts as an answer. Events such as `task_complete` and `turn_aborted` also end the live line.
- Claude Code records what waits in its own queue as `queue-operation`. Togle shows those messages as waiting.
- Reminders, hook output and command tags that Claude Code adds to a message are removed. Hidden, inactive and summarized Hermes rows are left out.

A tool call adds to a count of commands, reads, changes, searches or other tools. The live line names the kind of step, such as “Running a command”. The name of the tool, its input and its output stay in the agent's record.

A long conversation opens at its newest part. Togle reads an earlier part when someone asks for it.

## What an agent does now

| Agent | Evidence |
| --- | --- |
| Claude Code | The `status` in its note, which is `busy`, `waiting`, `shell` or `idle` |
| Codex | Events that start or end a turn in the conversation file, such as `task_started` and `task_complete`. Approvals and questions come from the screen. |
| Hermes | The screen |
| Grok | Session updates, the input box and the cancel indicator |
| Antigravity CLI | Step status, the input box and the cancel indicator |

The screen also decides when a record is missing. A sign that work ended has to stay on the screen for a second before the state changes.

## When an agent changes its format

1. Read the new name beside the old one. Earlier conversations stay on disk.
2. Treat only text that the agent shows to a person as an answer. Keep reasoning, tool input and internal notices out of Chat.
3. Add a new tool name to its kind of step in the activity module.
4. Add a made-up record of the new format to the tests and keep the old one.

| What it reads | File |
| --- | --- |
| Claude Code records | [claude.rs](../native/host/src/cli/transcript/claude.rs) |
| Codex records, and the lines of both | [jsonl.rs](../native/host/src/cli/transcript/jsonl.rs) |
| The Hermes database | [hermes.rs](../native/host/src/cli/transcript/hermes.rs) |
| Kinds of steps | [activity/mod.rs](../native/host/src/cli/transcript/activity/mod.rs) |
| Progress and answers | [turn.rs](../native/host/src/cli/transcript/turn.rs) |
| A sent message and its record | [merge.rs](../native/host/src/cli/transcript/merge.rs) |
| Conversations from outside Togle | [found](../native/host/src/cli/found) |
| The state of an agent | [evidence.rs](../native/host/src/cli/evidence.rs) |

Run the tests from `native/`.

```sh
cargo test --locked -p togle-native-host cli::
```
