# Native migration on build

23 December 2026

**22 of 30 checkpoints met, about 73%.** Rust runs the Dev workspace, and `build` holds only the Rust apps. The published releases still contain the [earlier apps](#earlier-apps).

This estimate uses five equally weighted checks for each of the [six rollout stages](native-rust-plan.md#rollout-after-the-first-demo). A check counts when the capability works in Dev or has passed an isolated rehearsal. The eight open checks include live-device and release tests. Their effort varies substantially. Use the [acceptance checks](native-rust-plan.md#native-acceptance-checks) to decide whether to ship.

| Stage | Met | What works | What remains |
| --- | ---: | --- | --- |
| Agents and profiles | 4/5 | Discover installed agents, start the selected CLI, isolate profiles and read account usage. | Check discovery against existing accounts on the updated desktop host. |
| Chat and control | 4/5 | Keep the process alive across disconnects, open its terminal from a task, keep drafts and attachments, and show progress and delivery status. | Verify takeover and background attachment from a second device with a live test session. |
| Devices and servers | 4/5 | Pair a phone, enforce and revoke access, run a headless host and retry interrupted SSH forwarding. | Verify **Show older sessions** between live devices within the existing permissions. |
| Tasks and Geni | 5/5 | Link tasks and Inbox items, edit schedules, use Geni chat and skills, prepare meetings and import earlier Geni records across account changes. | All five sampled flows passed. |
| Voice and meetings | 3/5 | Capture an image or dictate in Chat, record and replay meeting audio, and show captions in a voice build. | Finish system-wide shortcuts outside Windows and verify consent, microphone input, notes and recovery in a live meeting. |
| Release switch | 2/5 | Start Rust by default in Dev and rehearse updates and rollback with test profiles. | Test upgrades with populated workspaces, verify signed delivery on all five platforms and replace the earlier app on each platform as it qualifies. |

## What the checks establish

- **Sessions.** The [session tests](../native/host/tests/session.rs) cover the primary terminal, profile selection and a lost client. The [handoff test](../native/host/tests/session/moves.rs) uses a simulated Claude terminal and a running background job. Reattaching to the job leaves it running. A takeover of an external terminal is a separate, explicit action.
- **Remote access.** The [report filter](../native/host/src/reach_setup/reports/scope.rs) keeps working and waiting sessions. Its seven-day limit applies to inactive conversations discovered outside Togle. **Show older sessions** loads earlier ones in pages of 24. The [VPS tests](../test/dev-native-vps.test.mjs) simulate dropped connections and a busy host. A live network interruption still needs a rehearsal.
- **Agent states.** The [state tests](../native/host/src/cli/evidence.rs) check that Working, Waiting and Idle follow what the agent recorded. Claude Code and Codex ran through all three in a played session. Hermes writes no record, so its state comes from its screen.
- **Typing on another device.** The [typing tests](../native/terminal/src/ahead/) replay recorded terminals and check every letter that shows before the other computer answers. In the desktop window, letters appeared after 20 to 31 ms on a VPS with a round trip of 245 ms. The VPS confirmed a key after about 0.35 s. On the Android emulator a letter appeared after about 14 ms. A physical phone and a mobile network still need a test.
- **Saved data.** The [migration tests](../native/host/src/geni/storage/older.rs) cover old records, rollback, locked storage, damaged files and a full key store. The [record tests](../native/host/src/geni/storage.rs) include a file changed during import. The tests use disposable accounts.
- **Voice.** Windows tests include global shortcut handling. Parakeet and Whisper transcribed a generated sentence locally. This leaves microphone permission, interruptions and meeting recovery to check on hardware.
- **Platform coverage.** The Windows workspace and Android emulator ran tests. ARM64 Android, ARM64 iOS and the iOS simulator passed compile checks. The iOS dependency `block 0.1.6` produces a future compatibility warning. Linux installer and VPS fixtures ran offline. A macOS installer simulation on Linux provides no evidence about signing or launching on a Mac.

## Earlier apps

The Electron desktop app and the React Native phone app left `build` on 23 December 2026. Commit `67b3c08` is the last one with their source. The removal applies to `build` only, so `main` still has it.

These parts have no finished Rust replacement.

| Area | State in Rust |
| --- | --- |
| Releases | No published release contains the Rust apps. Signed delivery is unverified on all five platforms. An upgrade from a published release still needs a rehearsal with a populated workspace. |
| Updates | The Rust apps don’t look for new releases. A person installs each version with an [install script](releasing.md#native-desktop-previews). |
| Phone tasks and drafts | The controls that send them to Native Dev are in the earlier apps at `67b3c08`. No published release has them. [Copy personal phone tasks](../native/README.md#copy-personal-phone-tasks) |
| Speech files | Local dictation reads the speech files that the earlier desktop app installed. The Rust app cannot download them. |
| Shortcuts | Talk, Show and Task work system-wide on Windows only. On macOS and Linux they need the Togle window in front. Linux can add a system shortcut for the quick task. |
| Live calls | Meeting audio records the microphone. The other side of a call is not recorded. The host can keep [call transcripts and notes](../native/host/src/calls/), but no page in the window opens them. |
| Online calendars | The window reads calendars through an agent. The host has code for [Google and Outlook sign-in](../native/host/src/calendars/service.rs) and for changes to online events. No page uses it. |
| Other features | Geni workspaces, Agent Client Protocol agents, the microphone link with Togle Studio and the Pro waitlist have no Rust version. |

## Source saved for follow-up

These drafts are in the branch, but the apps do not compile them. Passing workspace tests do not exercise them.

| Area | Integration still needed |
| --- | --- |
| Detailed agent activity | Connect the [activity readers](../native/host/src/cli/transcript/activity/) and [step types](../native/session/src/agent_work.rs) to the transcript. Keep arguments and private output out of status updates. |
| Live calls | Connect the [two-sided capture draft](../native/host/src/voice/call.rs) and [call state](../native/session/src/voice/call.rs) to saved meetings. Check that a restart never resumes recording without consent. |

The next release rehearsal should use a populated disposable workspace and paired devices. Compare account ownership, grants, drafts, scheduled work and active terminal identity before the upgrade, after it and after rollback.
