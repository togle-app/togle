# How should Geni help developers with work and personal accounts?

Product research · 16 December 2026 · Design revised 17 December 2026 · Proposal for review

**One Togle, all agent profiles.** A developer opens one list of tasks, agents, messages or meetings. Work and Personal are example profile names. No one has to organize their accounts into teams before they can start. Geni lives in chat and opens the relevant item in Togle.

## Where work belongs

| Place | What belongs here | Example |
| --- | --- | --- |
| Tasks | Responsibilities, suggested follow-ups and scheduled jobs | Decide how to handle export dates on Jira EXP-42. |
| Agents | Coding sessions and terminals across connected profiles and devices | Follow the Storefront session implementing the decision. |
| Inbox | Background agents and updates that need attention | Answer Maya’s question about exports. |
| Meetings | Calendar, preparation, live help, decisions and follow-ups | Find a time for the export review and ask what is blocking the release. |

A ticket someone owns belongs in Tasks. A Jira mention that just needs an answer belongs in Inbox. A routine that checks Jira belongs in Tasks → Scheduled. The Jira skill teaches Geni how to do the work. Adding another service needs no new tab.

### Talk to a background agent

In Inbox, select **Email · Work** to ask a general question or select Maya’s email to discuss her release request. Both reach the same Work email agent. Its general conversation can point to several emails. Each email keeps its own history, draft and handled state. Desktop shows the list and conversation together. The phone opens one conversation at a time.

An agent represents an ongoing responsibility on one CLI profile. A schedule decides when it checks for updates. A report links the result to an individual source thread. The user can return through the report in **Tasks → Scheduled**, through Geni’s chat or directly from Inbox. Pausing a schedule leaves the agent and prior discussions available.

Opening an email or ticket leaves the coding session list unchanged. If a ticket already has work underway, **Open Storefront session** takes the user to that session in **Agents**. The user can return to the same task from the session.

Keep each discussion on its authorized device and profile. Store the reporting run ID on each finding. Keep both the sender and the agent visible. A follow-up can reopen a handled item. Keep an earlier draft separate from any later update so copying the draft includes only its text.

In the production code, [role setup](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/geni/team.ts) currently replaces an earlier assignment for the same role on a Geni account. Supporting Work and Personal email together will require multiple assignments. [Scheduled checks](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/geni/jobs.ts) already collect private summaries. The prototype proposes linking each one to a source thread and a direct conversation. Real connectors will need stable source IDs, verified profile access and a way to retrieve the original message on demand. A scheduled read or a conversation with an agent grants no permission to send a message.

### How one item stays connected

Open Tasks and select **EXP-42**. From there, open the original Slack message, the meeting decision or the agent session. Opening a message a second time leads back to the same task. A message without a task can become one with **Make task**. Both preview devices share the change.

For a persistent implementation, keep these relationships alongside local Markdown tasks.

- Give each task a stable local ID. Link it to sources through their native IDs within the provider and tenant or repository. Treat the ticket key, display title and Markdown line number as editable labels. Remember the originating thread when creating a task so repeating the action reopens it.
- Keep the source’s authorized profile and the session’s device and profile on the relevant links. A task can have several messages, meetings and runs. Showing links together grants no worker access to another profile’s data.
- Keep local completion, a handled message, an external issue transition and the agent’s run state independent. Marking a task done in Togle leaves Jira unchanged. One Slack message, one email and a meeting about EXP-42 still represent one responsibility.
- Recheck the expected sign-in and service before a run. A change, ambiguous match or offline host pauses the affected action. Never silently reroute a job to another profile. Leave unrelated work available.
- The preview uses in-memory examples and resets on reload. Production would need persistent links, idempotent creation and conflict handling across devices. The current Markdown file alone cannot carry these relationships.

The starting assumption for this design is that a company has already connected its coding agent to work services. The survey below covers how developers work. It does not measure how many already have those connections.

## One set of skills across profiles

A skill describes how to do a job. Each assignment names the CLI profile that should run it. One profile can handle several roles. For example, a developer with two Codex sign-ins could choose these assignments.

| Role | Work · Codex | Personal · Codex |
| --- | --- | --- |
| Meetings | Prepare for a design review and capture agreed follow-ups from available notes. | Prepare for a volunteer call and collect the developer’s commitments. |
| Email | Surface a customer question that needs an answer. Draft a reply. | Flag an appointment confirmation and its deadline. |
| Communication | Find a Slack thread waiting on the developer’s decision. | Find unanswered questions in a connected community chat. |
| Tickets and code reviews | Flag a blocked Jira issue or a GitHub review request. | Check reviews on a personal project, if requested. |

Inbox brings email, messages, mentions and threads together. If an email and a chat mention concern the same decision, Geni can report it once with both sources within that account.

## Recognizing a profile on several devices

The execution target is a device plus a CLI profile. A person can use two Codex profiles in one repository or the same sign-in on two computers. Keep all targets available together in **Agents**. Show the profile and device when they help distinguish a session. Ask a question only if the choice affects the action.

| Evidence | What Togle can infer |
| --- | --- |
| Different devices or CLI configurations | Distinct places to run an agent. They may share one subscription. |
| Same provider, verified user and selected organization or workspace IDs | The same sign-in context can be grouped across devices. Keep access grants attached to each target. |
| Same nickname, email, CLI directory, plan tier or reset time | Insufficient evidence for an automatic match. Keep the profiles available separately. |
| Explicit shared allowance from a provider or an owner-confirmed link | Count that limit once. A link affects usage accounting only. |
| Ambiguous billing or API access | Show usage per profile when available. Avoid adding it up or promising extra capacity. Ask about shared limits only when that affects a decision. |

**Current implementation.** [Sign-in detection](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/runners/account.ts) hashes a small set of public status fields on the host. [Account groups](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/shared/geni-accounts.ts) combine verified matches. [Usage routing](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/shared/geni-logic.ts) treats a verified match as one allowance by default and supports explicit links. This is a scheduling assumption. A user on a [Business plan](https://help.openai.com/en/articles/20001155-managing-credits-and-spend-controls-in-chatgpt-business) can have included usage and access to shared workspace credits at the same time. A single group cannot model both limits exactly.

**Provider checks, 17 December 2026.** The [Codex adapter](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/runners/codex.ts) passes only the nested account to the detector. The [public response](https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/schema/typescript/v2/GetAccountResponse.ts) has an optional user ID alongside it. Version 0.177.4 exposes the [selected workspace ID](https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/schema/typescript/v2/AccountSession.ts) through experimental account sessions. A future adapter could check both for the active session where supported. Do not rely on a workspace’s display name. The [Claude Code status command](https://code.claude.com/docs/en/cli-reference) on version 2.1.348 exposed an organization and plan here, with no stable user ID in that response. The [Claude adapter](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/runners/claude.ts) should leave that match unverified. These checks establish the shape of local status data. They do not verify any live pair of subscriptions.

**One limit of detection.** In a two-device test using the public Codex fields, the same email and plan with different workspace names produced equal tentative sign-in tags. Togle still kept the two profiles separate. On a single profile, a switch between those workspaces could go undetected. A saved profile label alone cannot authorize unattended use of sensitive sources. Check the service identity independently and pause a sensitive action when the expected identity cannot be verified.

**API mode.** [OpenAI rate limits](https://developers.openai.com/api/docs/guides/rate-limits) can apply across an organization or project. [Anthropic limits](https://platform.claude.com/docs/en/api/rate-limits) apply to the organization with optional workspace limits. Separate keys can share an allowance. Use provider-reported scope for each limit when available. A billing link must never select the account that can read mail or post to Jira.

If two device profiles may share usage, Geni can ask “Do Codex on Laptop and Codex on Desktop share a limit?” Offer **Yes, shared**, **No, separate** and **I’m not sure**. Skipping the question leaves the profiles usable. Bind a confirmation to both current sign-ins. A sign-in change invalidates it. Do not copy tokens, share permissions, or forward one profile’s transcripts to another to resolve a match.

## The first conversation

Keep the [Set up AI action](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/docs/prototype/README.md#step-0--connect-ai) when Geni lacks a usable ChatGPT or API connection for Geni. A CLI profile may already have access to mail and calendars. Leave those sign-ins intact. A shared timeline is a local display. Only send the necessary, authorized context for each action to the selected model.

Use the profile on the selected item, the user’s explicit instruction or a verified assignment for this job. Resolve conflicts before reading. If two mailboxes are eligible, ask once in chat. When asked for both, get each result under its own profile and present them together with attribution.

### Starting with zero, one or several accounts

Start with the task. A user who asks “Check my email” has already answered the opening question. Togle checks locally which **authorized profiles can do this task**. It can inspect known sign-in status without reading messages. It must verify service access separately. A CLI sign-in alone cannot tell us which inbox it can use.

| What Togle knows | What Geni does |
| --- | --- |
| No agent signed in | Offer the sign-in for the installed CLI and a way to use an existing profile. Keep chat available. When the provider returns, check the actual account and resume the original request. |
| One usable account | Name it with the first private result. Skip the account picker. If the user asked for Personal and only Work is available, leave Work untouched. |
| Several accounts | Honor an explicit choice or a verified assignment for the task. Otherwise ask “Which inbox should I check?” Offer the relevant account names. Wait for a choice before opening mail. |
| Detection failed | Say the check failed and offer to retry. Preserve existing profiles and the original task. |

**When there is no agent yet.** If the task only needs Geni, keep going. When a task needs a worker, guide the person through choosing an approved CLI, installing it if needed and signing in through the provider. If a company manages access, help them find the existing company setup. Never request a password, token or key in chat.

**When someone already has several sign-ins.** Check known profiles, including the CLI’s default. A custom shortcut or configuration folder may be invisible. Offer **Use existing sign-in** to choose that folder in Togle’s existing Agent accounts settings. Keep credentials where they are. Two CLIs can point to one account and one CLI can have several profiles. Avoid asking twice about a confirmed identity. A shared email address, folder or display label alone cannot establish a match.

**How long a choice lasts.** Keep a choice for the immediate follow-up. A new task resolves its own profile. Save a default only for the requested role when the user asks. Recheck the identity before a later run. If it changes, stop and clarify. Never assume a schedule or permission to send from a one-time request.

### One calendar event, one Geni conversation

The calendar lives in Meetings. Geni uses the same agenda and event editor the developer can open directly. A general request for today’s agenda can show both connected calendars. Inside a Work meeting, Geni shows Work titles and checks all connected calendars for conflicts. Personal commitments appear only as busy time. Calendar sign-in and permission to read agents are separate decisions.

**Example in the export review**

> **Developer** — Has the UTC fallback passed?
>
> **Geni** — The UTC fallback test is still running. I don’t have a passing result yet.

The developer is trying to decide what to tell a customer. Geni combines test status from an existing Claude Code session with Maya’s email deadline. **Prepare brief** belongs to the meeting. It never creates a meeting agent. Meeting sources lets the developer find existing sessions by project or CLI, add several mailbox agents together and check each summary before including it. The calendar’s account determines which profiles are eligible. Suggestions never grant access. A source count keeps the meeting view compact even with many agents.

After everyone agrees, the developer can use Geni for live answers or take notes alone. A live question goes to Geni. A slower check can go to an existing agent while Geni stays available. Only the question the developer types goes to the chosen agent. **Use with Geni** adds the result to the live context.

Stopping notes returns to the same meeting and conversation. The developer can ask what Geni suggested and accept a follow-up once. Private turns stay on the desktop that took notes. Moving the meeting keeps its history. A later occurrence starts a new conversation. **Volunteer planning** uses Personal email and the Volunteer site session. It has no access to the export review’s drafts or answers.

See [the implementation notes](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/docs/prototype/README.md#implementation-notes) for the current calendar and message contracts and the required changes to live context and private history.

## How setup should work

- **Already connected.** Reuse the requested profile’s existing access. Check only the sources needed for the request. Skip connector setup and repeated sign-ins when access works.
- **Partly connected.** Give the useful result first. For example, “I found the meeting and the Slack question. I couldn’t check Work email.” Offer help with just that missing connection. Guide setup one step at a time or use the automatic setup authorized for this profile.
- **Same roles on both accounts.** Reuse the skill instructions. Bind sign-ins, sources, drafts, permissions and schedules to their profiles. A request to set up both profiles does not authorize sending messages or scheduling checks. If a sign-in changes, pause the affected work. Never fall back to another account.
- **Repeat on request.** After confirmation, “Prepare me for work meetings every morning” belongs to Work in **Tasks → Scheduled**. Personal can stay on demand. Pausing or removing a role in one account leaves the other account and both CLI sign-ins intact.

## What to review first

Review **one meeting from calendar to follow-up** first. Ask a developer to move a meeting around a personal appointment, find the source of a deadline, take notes with live AI off, then enable Geni and run a background check. Verify that they can tell who receives their question and what carries into the next meeting. Review email and communication separately. For “Where did I leave EXP-42?”, compare the ticket’s acceptance criteria with the last verified session update and identify the next decision. If the session is unavailable, explain what the ticket alone establishes.

Togle already has [meeting preparation and follow-up](../geni.md#prepare-and-run-a-meeting) and [profile-based team skills](../geni.md#set-up-my-team) for email, Jira, Slack and GitHub. The combined brief and continuous private conversation are design proposals. The current [team assignment logic](https://github.com/togle-app/togle/blob/67b3c08d0bf302d68001daef4fb05dea792489ae/src/main/geni/team.ts) selects one worker per role within a manager account and workspace. Using separate Work and Personal workspaces lets each have its own Email assignment. Two profiles in a single team cannot both hold that role today.

## Why focus on this work?

The [2026 Stack Overflow Developer Survey](https://github.com/StackExchange/Survey/tree/b0b7590cc3da89ba80f5d195f60cb328a941b1fd/packages/archive/2026) includes **8,934 employed developers** who primarily write code, are individual contributors and reported an employer size. The figures below are calculated from the public responses. Denominators vary with question participation.

| What respondents reported | What to test in Geni |
| --- | --- |
| **80.0%** (5,046/6,310) named teammates among frequent sources of work answers. **65.7%** (3,574/5,437) said important context lives in people’s heads. | Help the developer ask the right person when the answer is undocumented. |
| **68.7%** (3,814/5,553) chose both goals or requirements and code, repositories or technical documentation among up to five important kinds of context. For past-year Claude Code or Codex users it was **70.0%** (2,202/3,146). | Connect the intended outcome to what the code or test does. |
| **37.8%** (2,108/5,574) often or very often discovered important context after starting or finishing a task. **77.6%** (4,700/6,059) rated source attribution important or very important when judging an AI technical answer. | Find gaps before implementation. Link the original evidence. |
| Among **1,686** respondents whose weekly work included both activities, **58.4%** (985) had delegated technical review to AI in the past 30 days and **9.2%** (155) had delegated cross-team coordination. | Start with private review help. Draft any follow-up for the developer. |

**Include contractors on company teams.** Among independent contractors, freelancers and the self-employed, **51.6%** (604/1,171) named teammates. The figure was **68.9%** (388/563) for those reporting an employer size in an employee band and **34.3%** (202/589) for those reporting solo work. A further 19 did not specify size. Team dependence is a useful recruiting criterion. The survey cannot tell us who served a client.

### How answers varied by employer size

Respondents chose the single biggest factor making work harder in the prior six months. The table shows the two leading factors and a separate question about company AI tools.

| Employer size | Unclear priorities or requirements | Inefficient processes, workflows or coordination | One or a few approved AI tools or models |
| --- | --- | --- | --- |
| Under 100 | **22.1%** (633/2,862) | 13.7% (391/2,862) | 44.8% (919/2,051) |
| 100–999 | **19.2%** (418/2,181) | 17.0% (371/2,181) | 61.0% (962/1,578) |
| 1,000+ | 16.0% (448/2,797) | **18.3%** (513/2,797) | 65.8% (1,358/2,064) |

Each leading answer came from a minority. Use the task to guide the reply and skip the company-size questionnaire. Reports about tool use describe respondents’ workplaces. They cannot establish which account is approved for a given task.

### Evidence from developer teams

- [Atlassian’s 2026 developer experience research](https://www.atlassian.com/blog/developer/developer-experience-report-2026) identified finding information as the leading source of friction, followed by meetings and switching context.
- [A survey of 860 Microsoft developers](https://www.microsoft.com/en-us/research/publication/to-copilot-and-beyond-22-ai-systems-developers-want-built/) found demand for help gathering evidence while developers retained control over decisions. In [a small workplace study](https://arxiv.org/abs/2610.33588), 11 developers turned to agents for technical information and colleagues for organizational decisions. The latter is a preprint.
- [Meta’s code review experiment](https://engineering.fb.com/2022/11/16/culture/meta-code-review-time-improving/) found that targeted reminders with review context shortened average review time by 7% excluding weekends. This supports testing starting with a review request. Togle’s private chat would be a different intervention.

## What to test before approving a skill

Use the same chat prototype for the account examples and the sample call for live help. Recruit developers with zero, one and several CLI sign-ins. Include two sign-ins to the same CLI, a contractor switching clients and a company account with restricted access. Before suggesting examples, ask what they needed for their last meeting or when resuming a ticket.

1. Ask the same question in Work and Personal. Give both accounts a meeting with the same title and different decisions. Every source and draft should belong to the selected account.
2. With working connections, count unnecessary setup steps. The target is zero. Remove Work mail access in the fictional example. Geni should report the gap and still use available Work sources.
3. Ask for a Work-only morning brief. Ask for a Personal meeting in the same chat. Verify that the Work schedule still uses its original profile and the Personal reply contains only Personal sources. A changed sign-in must never redirect a pending check.
4. During the sample call, ask Geni for a reply, then ask Storefront to check the test. Before choosing **Use with Geni**, ask the developer which service has the transcript and which details Geni can use. End the meeting and find the proposed task.

Compare time to a verified next action with the developer’s usual approach. Record unnecessary questions and whether the developer can identify which account Geni used. Reject any flow that mixes accounts or invents evidence. This test has yet to run.

<details>
<summary>Sample, checks and limits</summary>

Derived from the [Stack Overflow 2026 Developer Survey public data and schema](https://github.com/StackExchange/Survey/tree/b0b7590cc3da89ba80f5d195f60cb328a941b1fd/packages/archive/2026) by Stack Overflow. The database is licensed under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) and its contents under [DbCL 1.0](https://opendatacommons.org/licenses/dbcl/1-0/). Stack Overflow [recruited through its sites and email](https://survey.stackoverflow.co/2026/methodology) from June 23 to August 5, 2026. This is a voluntary, self-reported sample, with one row per response. Employers can appear more than once.

- Start with 30,903 distinct `ResponseId` values. Keep `Employment` employed (20,259), `CodeMain` primary coding (16,617), and either individual contributor option in `ICorPM` including senior or staff (13,723). Keep `Role` beginning with `Developer, ` or equal to `Software engineer` (9,495). Keep the seven employee bands of `OrgSize` (8,934). Size refers to the primary employer. Solo, unknown and missing sizes are excluded.
- For the comparison, replace employment with the combined independent contractor, freelancer or self-employed option and remove the size filter (1,783). Separate respondents choosing the solo size option from those choosing one of the seven employee bands. For the agent subset, keep employees selecting Claude Code or OpenAI Codex in `AICodeAgentHaveWorkedWith` (3,519). This indicates past-year use anywhere.
- Count each person once per option, without weights. Split multiple selections at semicolons. Exclude missing responses per question and retain explicit negative and unsure answers. Use `KnowledgeQ` and `ContextSelect` (up to five selections each), `ContextProblems`, `ContextFreq`, `KnowledgeSourceAI`, `JobDifficulty` and `AITry`. For delegation, require both review and coordination in `RoleFunctions` and a valid `KnowAgentDelegate` response. Omitting three people who also selected “none” on either task question gives 58.5% and 9.2%.
- The survey includes public-sector employees and does not identify company ownership. Excluding government, education, research, nonprofit or social services, other and missing industries leaves 6,858 developers. The share selecting both requirements and technical context is similar at 69.1% (3,229/4,675). Excluding inconsistent “no additional context” combinations in the original cohort gives 68.8% (3,802/5,526).
- Both files matched the archive’s SHA-256 checksums. Response counts matched the schema and selected totals matched the published [work](https://survey.stackoverflow.co/2026/work/data), [knowledge](https://survey.stackoverflow.co/2026/knowledge/data) and [AI](https://survey.stackoverflow.co/2026/ai/data) results. Differences across groups are descriptive. The survey did not ask developers to choose Geni features.

</details>
