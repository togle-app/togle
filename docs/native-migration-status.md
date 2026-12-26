# State of the Rust version

25 December 2026

The branch `build` holds only the Rust apps. The published releases still contain the [earlier apps](#earlier-apps). This page says what the Rust version does, which tests check it and what nobody has tried yet.

## What is there

| Area | What works in the code |
| --- | --- |
| Sessions | Start Claude Code, Codex, Hermes and other terminal agents, keep them running without a window, show Chat and the terminal, take over a conversation from another terminal |
| Tasks | Lists, projects, links to sessions, suggestions, scheduled jobs with their history, a checklist file |
| Geni | Chat, commands, reviews before each change, goals with several sessions, skills, memory, setup of background checks |
| Working together | Two sessions read each other’s progress and send messages after you allow it, on one computer or between paired ones |
| Inbox and Calendar | Reports from agents that read Email, Slack, Jira, GitHub and a calendar, drafts, meeting briefs |
| Devices | Pairing of computers, servers and one phone, permissions for each device, a recovery key, a host without a window on Linux |
| Voice | Dictation, screenshots with words, meeting recordings up to 16 hours, transcripts on the computer, live captions and online transcripts through OpenAI |
| Updates | A copy of the data before a version changes it, a rollback, signed packages and install scripts |

## What the tests check

These tests use made-up accounts and pretend agents. None of them signs in to a real service.

| Subject | Tests |
| --- | --- |
| Sessions, their terminals and a lost window | [session.rs](../native/host/tests/session.rs) and the files in [session](../native/host/tests/session) |
| Take over and background jobs of Claude Code | [moves.rs](../native/host/tests/session/moves.rs) |
| Working, Waiting and Idle | [evidence.rs](../native/host/src/cli/evidence.rs) |
| The copy of the data before an update | [earlier_data](../native/host/src/earlier_data/tests.rs) and the [start of a real host](../native/host/tests/session/earlier_data.rs) |
| An update that waits for idle agents, and the way back | [bundle_update.rs](../native/host/tests/bundle_update.rs) |
| Records of earlier versions, damaged files and a locked key store | [older.rs](../native/host/src/geni/storage/older.rs) and [storage.rs](../native/host/src/geni/storage.rs) |
| Letters that show before a paired computer answers | [ahead](../native/terminal/src/ahead) |
| Terminal output of real programs | [replay.rs](../native/terminal/tests/replay.rs) with its recordings |
| Pairing, relay and permissions between real hosts | `npm run dev:check` with the `paired-*.mjs` files in [native/tests](../native/tests) |
| Dropped connections and a busy server | [dev-native-vps.test.mjs](../test/dev-native-vps.test.mjs) |
| Install scripts and signatures | [install-scripts.test.mjs](../test/install-scripts.test.mjs) |

The workflow [native-dev.yml](../.github/workflows/native-dev.yml) also has steps for a Linux desktop without a screen, a Mac, an iPhone simulator and signed packages with a throwaway key. They show that the programs build, start and update there. They don’t replace a person who uses them.

## What nobody has tried yet

- **Mac.** Nobody has worked with the Rust version on a Mac. This includes VoiceOver, the microphone, the Keychain from a signed app and an Intel Mac. No package has been signed with a Developer ID and notarized.
- **Linux desktop.** Nobody has worked with the window on a Linux desktop, with its microphone or with the screenshot tool of the system.
- **iPhone.** The app has not run on an iPhone. It needs an Apple signing identity and a provisioning profile.
- **Real accounts.** Checks of Email, Slack, Jira, GitHub and calendars have not run against real accounts.
- **Signed delivery.** No Rust release exists for any of the five platforms. [Before the first Rust release](releasing.md#before-the-first-rust-release)

These parts also need a check by a person, because no test covers them: a physical phone on a mobile network, a meeting with other people, a microphone that stops during a recording, scheduled jobs over several days, and the move of a full workspace from a published release.

Before a release, use a copy of a full workspace and paired devices. Compare the owner of each account, the permissions, drafts, scheduled work and running terminals before the update, after it and after the way back.

## What is planned

- Backup and sync of scheduled reports for Pro. The reports stay on the computer that wrote them.
- A page for saved calls. The host can keep [transcripts and notes of calls](../native/host/src/calls.rs), but no page in the window opens them.
- A sign-in for Google and Outlook calendars. The host has the [sign-in and the changes to events](../native/host/src/calendars/service.rs), but no page starts it. Until then an agent reads the calendar.
- A recording of both sides of a call. Meeting recordings hold only your microphone.

## Earlier apps

The Electron desktop app and the React Native phone app left `build` on 23 December 2026. Commit `67b3c08` is the last one with their source. The removal applies to `build` only, so `main` still has it.

These parts have no finished Rust replacement.

| Area | State in Rust |
| --- | --- |
| Releases | No published release contains the Rust apps. |
| Updates | The Rust apps don’t look for new releases. A person installs each version with an [install script](releasing.md#native-desktop-previews). |
| Phone tasks and drafts | The controls that send them to Native Dev are in the earlier apps at `67b3c08`. No published release has them. [Copy personal phone tasks](../native/README.md#copy-personal-phone-tasks) |
| Shortcuts | The keys for dictation, Show and talk and the quick task work system-wide on Windows only. On macOS and Linux they need the Togle window in front. Linux can add a system shortcut for the quick task. |
| Live calls | The other side of a call is not recorded, and no page opens saved calls. |
| Online calendars | An agent reads them. No page signs in to Google or Outlook. |
| Other features | Geni workspaces and Agent Client Protocol agents have no Rust version. |

## Source without a use

These files are in the branch, but no program compiles them. Passing tests say nothing about them.

| Area | What is missing |
| --- | --- |
| Details of each step in Chat | The [readers](../native/host/src/cli/transcript/activity) `claude.rs`, `codex.rs` and the files that belong to them. Chat shows the kind of the current step and the number of steps. Before the details are added, arguments and private output have to stay out of them. |
| Recording of both sides of a call | The [capture](../native/host/src/voice/call.rs) and its [state](../native/session/src/voice/call.rs). A restart must never go on recording without consent. |
