import { useRef } from 'react'
import { put, walk } from './store'

const A = ({ to, children }) => <a href={to} target="_blank" rel="noopener noreferrer">{children}</a>
const Has = ({ is }) => <span className="has" data-has={is}>{{ yes: 'Exists', part: 'Partly', no: 'To build' }[is]}</span>
const Show = ({ step, children }) => <button type="button" className="link" onClick={() => { put({ mode: 'design' }); walk(step) }}>{children}</button>

const PARTS = [['answer', 'The short answer'], ['steps', 'Before and after'], ['geni', 'Jobs for Ask Geni'], ['places', 'You and your devices'], ['evidence', 'Evidence'], ['accounts', 'Connecting accounts'], ['order', 'What to build first'], ['tests', 'How to test it'], ['decide', 'Your decisions']]

const POINTS = [
  ['Let Geni do the setup and ask once', 'Setting up an inbox today means picking a computer, project, account, time zone and schedule, then confirming. The calendar asks for the same five again. Togle can fill in all of them. Geni should show one plan in plain sentences, with one Set up button.', 'start', 'See the first launch'],
  ['Use the sign-ins developers already have', 'Claude Code and Codex can already hold connections to mail, calendars, Slack and GitHub. Togle can list those and use them. People sign in again only for what’s missing.', 'start', 'See what Geni finds'],
  ['Give inbox and calendar to the person, and sessions to the device', 'Mail and meetings look the same on every screen, with a label for the account. An agent, its terminal, its branch and its plan limit stay with the computer that runs them.', 'devices', 'See the devices'],
  ['Keep one list of what needs you', 'Approvals, agent questions, replies, reviews and meeting conflicts go in one list with one number. The phone shows the same list.', 'today', 'See Today'],
  ['Connect the inbox to the terminal', 'When a colleague asks “can we ship on Friday?”, the answer sits in a test run. Geni can draft the reply from that run and send it when the tests pass. Mail apps can’t see the test run.', 'inbox', 'See the reply'],
  ['Open with a prompt', 'A terminal replacement has to accept a command in its first second, with the person’s own theme, font and shortcuts, and without an account.', 'terminal', 'See the terminal']
]
const STEPS = [
  ['Set up inbox and calendar', 'Connect an AI account for Geni. Review five settings for email and confirm. Review the same five for the calendar and confirm.', 'Press Set up. Sign in to Google if no agent has that calendar yet.'],
  ['Answer “can this ship on Friday?”', 'Read the Email chat. Open the task to check the tests. Go back, ask for a draft, send it.', 'Read the draft and approve it. It goes out when the tests pass.'],
  ['Find 30 minutes with a colleague', 'Calendars that come in through an agent are read-only. A direct connection can send invites, and it first asks for the client ID of your own Google app.', 'Press Find a time, pick one of three, send.'],
  ['Give the phone access', 'Review eight permissions, and saved chat history separately.', 'Scan a code. Change the one access level if you want to.'],
  ['Close the laptop while agents work', 'The agents stop. The scheduled jobs on that laptop stop too.', 'Continue the session on a server that stays awake.']
]
const JOBS = [
  ['Set up accounts, devices and checks', 'Replaces two reviews of five settings each', 'part', 'Reviews each service on its own. Needs a list of existing connections and one combined plan.'],
  ['Sort mail by whose turn it is', 'One list for all accounts, one entry per topic', 'part', 'Checks each service. Needs to merge email, Slack and Jira about the same topic.'],
  ['Draft replies from what agents are doing', 'Saves the trip between mail, task and terminal', 'part', 'Drafts replies. Needs a link between a conversation and a session, and “send when”.'],
  ['Find a time and send the invite', 'Saves a round of “does 2 PM work?”', 'part', 'Creates and moves events on a directly connected calendar. Needs guests’ free times and a way to pick one.'],
  ['Write the brief and the notes', 'Shows what changed since the last meeting', 'part', 'Writes a brief on the desktop when you ask. It should start by itself. Notes still need a test in a live meeting.'],
  ['Explain a failed command', 'Answers in the pane where it failed', 'part', 'Can read sessions. Needs to know where each command starts and how it ended.'],
  ['Put work on the right device', 'Work goes on when a laptop sleeps', 'part', 'Suggests a server for new checks. Can’t move a running session yet.'],
  ['Change a setting you name', 'No hunting through Settings', 'part', 'Opens the right control. Small changes should happen at once, with Undo.'],
  ['Turn a request into a routine', '“Every weekday at 8” is enough', 'yes', 'Creates scheduled jobs after a review.'],
  ['Say what it did and why', 'People trust what they can check', 'part', 'Lists activity. Each entry needs a reason and Undo.']
]

const FINDINGS = [
  { title: 'People stop reading approval prompts',
    found: <>Claude Code users approved 97% of permission prompts. In a test with 1,053 paid participants, people caught a planted dangerous command 13.6% of the time.</>,
    limit: 'Anthropic ran the test on its own product. The participants were paid testers.',
    so: 'Reading files and running tests need no answer. Commands that delete or publish say in plain words what will be lost, and the safe choice comes first.',
    from: <A to="https://claude.com/blog/auto-mode-default-in-claude-code">Anthropic, August 7, 2026</A> },
  { title: 'Checking is the limit when agents run in parallel',
    found: <>In a study with 16 developers, a tool that showed parallel agents as cards with a clear state raised task throughput by 63%. 14 of the 16 preferred it. Their sense of control didn’t improve by a significant amount. DX reports that three agents at once is the most common setup, and two to four the usual range.</>,
    limit: 'Small study with short coding tasks.',
    so: 'The design is built for three to six sessions. It spends its space on what needs an answer, and less on what is running well.',
    from: <><A to="https://arxiv.org/abs/2609.33113">Microsoft Research, September 2026</A> and <A to="https://getdx.com/blog/orchestrating-agents-has-a-limit/">DX, December 2026</A></> },
  { title: 'A third of the workday goes to prompting and checking',
    found: <>Researchers watched 11 developers for about 15 hours. 33.4% of the time went to writing prompts or checking AI answers.</>,
    limit: '11 people whose days differed a lot. Task switches ranged from 0 to 101.6 an hour.',
    so: 'Tests, changes and the question sit next to the button that answers it.',
    from: <A to="https://arxiv.org/abs/2610.33588">Shadowing study, October 2026</A> },
  { title: 'Filled-in choices get accepted',
    found: <>An analysis of 58 studies with 73,675 people found that defaults change what people choose, by a medium to large amount (d = 0.68).</>,
    limit: 'Some studies found no effect and two found the opposite. So the filled-in choice has to be the careful one.',
    so: 'The plan arrives filled in. “Ask before sending” is the default, never “send”.',
    from: <A to="https://www.cambridge.org/core/journals/behavioural-public-policy/article/when-and-why-defaults-influence-decisions-a-metaanalysis-of-default-effects/67AF6972CFB52698A60B6BD94B70C2C0">Behavioural Public Policy</A> },
  { title: 'A reason matters more than timing',
    found: <>In a study with 473 people, explaining why an app wants a permission mattered more than when it asked.</>,
    limit: 'The study covered phone apps. The authors say no single approach fits every case.',
    so: 'Each line of the plan says what Togle will do with the access. Sign-ins come last, after the person knows what they’re for.',
    from: <A to="https://www.usenix.org/conference/usenixsecurity21/presentation/elbitar">USENIX Security</A> },
  { title: 'Developers reject a terminal that asks for a login',
    found: <>Warp dropped its required login in November 2024 after hundreds of developers complained. cmux, a terminal for running agents, has 29,300 GitHub stars. It keeps the person’s Ghostty settings and puts a ring around a pane when its agent needs an answer. It runs on macOS only.</>,
    limit: 'Stars show interest, not daily use.',
    so: 'No account at launch. Togle keeps the theme, font and shortcuts. Windows and Linux are open ground for a native app.',
    from: <><A to="https://www.warp.dev/blog/lifting-login-requirement">Warp</A> and <A to="https://github.com/manaflow-ai/cmux">cmux</A></> },
  { title: 'Mail apps now sort by action, and offer times',
    found: <>Gmail’s AI Inbox has two parts: suggested to-dos, and topics to catch up on. Its scheduling help puts free times in the reply, and the other person books one.</>,
    limit: 'Google hasn’t published how well either works.',
    so: 'Togle sorts by whose turn it is: yours, Geni’s, someone else’s or nobody’s. It can do what Gmail can’t, because it knows what your agents are doing.',
    from: <><A to="https://workspaceupdates.googleblog.com/2026/10/gmails-ai-inbox-is-rolling-out-to-paid-Workspace-users.html">Google Workspace Updates</A> and <A to="https://support.google.com/mail/answer/16865189">Gmail Help</A></> },
  { title: 'An empty chat box is hard to use',
    found: <>Jakob Nielsen describes an “articulation barrier”: many people struggle to put what they want from an AI into writing.</>,
    limit: 'One expert’s argument.',
    so: 'You can open Geni without a question. It suggests requests that fit the screen you’re on, and every answer is a card with one main button.',
    from: <A to="https://www.uxtigers.com/post/ai-articulation-barrier">Jakob Nielsen, UX Tigers</A> }
]

export function Research() {
  const box = useRef(null)
  const go = id => box.current.querySelector('#' + id).scrollIntoView({ behavior: 'smooth' })
  return (
    <main className="research" ref={box}>
      <div className="research-in">
        <nav className="toc" aria-label="On this page">{PARTS.map(([id, name]) => <button type="button" key={id} onClick={() => go(id)}>{name}</button>)}</nav>
        <article>
          <h1>Setup, inbox and meetings should take one OK</h1>
          <p className="stand">What to change in Togle, what the evidence says, and what the Rust app already has. December 23, 2026.</p>

          <section id="answer">
            <h2>The short answer</h2>
            <ol className="points">{POINTS.map(([title, text, step, link]) => <li key={title}><div><h3>{title}</h3><p>{text}</p><p><Show step={step}>{link}</Show></p></div></li>)}</ol>
          </section>

          <section id="steps">
            <h2>Before and after</h2>
            <div className="scroll-x"><table><thead><tr><th>What you want</th><th>In Togle now</th><th>In this design</th></tr></thead><tbody>{STEPS.map(row => <tr key={row[0]}>{row.map((cell, i) => <td key={i}>{cell}</td>)}</tr>)}</tbody></table></div>
          </section>

          <section id="geni">
            <h2>Jobs for Ask Geni</h2>
            <p>Geni helps most with work that crosses accounts, devices and agents. Inside one coding session, Claude Code or Codex already does the job.</p>
            <div className="scroll-x"><table><thead><tr><th>Job</th><th>Why it helps</th><th>Rust app</th><th>What it does now, and what’s missing</th></tr></thead><tbody>{JOBS.map(([job, why, has, gap]) => <tr key={job}><td>{job}</td><td>{why}</td><td><Has is={has} /></td><td>{gap}</td></tr>)}</tbody></table></div>
          </section>

          <section id="places">
            <h2>You and your devices</h2>
            <p>You asked if inbox and calendar should depend on the account or be unified. Unify the view and keep the account as a label. A reply leaves from the account that received the message, and colleagues see personal events as busy without the title.</p>
            <div className="two">
              <div><h3>Follows you to every screen</h3><ul><li>Inbox, all accounts</li><li>Calendar, all accounts</li><li>The list of what needs you</li><li>To-dos you haven’t started</li><li>What Geni may do, and what it did</li></ul></div>
              <div><h3>Stays on one device</h3><ul><li>Terminals and agent sessions</li><li>Folders, branches and changes</li><li>Agent sign-ins, and what’s left of each plan</li><li>Schedules</li><li>Permission to run commands there</li></ul></div>
            </div>
            <p style={{ marginTop: 20 }}>A to-do follows you until you start it. From then on it belongs to the device that runs it. One device reads mail and calendars for all of them, and a server that never sleeps goes first.</p>
          </section>

          <section id="evidence">
            <h2>Evidence</h2>
            <p>Each finding lists what it changed in the design and how far to trust it. I read studies, product pages and Togle’s own code and documentation. No user has tried this design yet.</p>
            <div style={{ marginTop: 18 }}>{FINDINGS.map(f => <div className="finding" key={f.title}><h3>{f.title}</h3><p>{f.found}</p><dl><dt>In Togle</dt><dd>{f.so}</dd><dt>Limits</dt><dd>{f.limit}</dd><dt>Source</dt><dd>{f.from}</dd></dl></div>)}</div>
          </section>

          <section id="accounts">
            <h2>Connecting accounts</h2>
            <p>There are three ways to reach mail and calendars. I’d ship them in this order.</p>
            <div className="scroll-x"><table><thead><tr><th>Way</th><th>What the person does</th><th>What it costs</th></tr></thead><tbody>
              <tr><td>1. Through Claude Code or Codex</td><td>Nothing, if it’s connected there</td><td>Each check uses the agent’s plan. Claude’s <A to="https://support.claude.com/en/articles/10166901">Google connection</A> can send mail, create events and compare free times, and asks before it sends by default. In Claude Code these connections <A to="https://code.claude.com/docs/en/mcp">load only with a claude.ai subscription</A>. OpenAI’s documentation shows drafts for Codex. I found nothing there about sending.</td></tr>
              <tr><td>2. Togle’s own Google Calendar sign-in</td><td>One page at Google</td><td>The app has this connection. Today it asks each person for the client ID of their own Google app. If Togle registers once, people only see Google’s page. Google calls this access <A to="https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification">sensitive</A>. Its review takes up to 10 days.</td></tr>
              <tr><td>3. Togle’s own Gmail sign-in</td><td>The same page</td><td>Reading mail is <A to="https://developers.google.com/workspace/gmail/api/auth/scopes">restricted</A>. Google estimates <A to="https://support.google.com/cloud/answer/13463817">6 weeks for the review</A>, and stops an unverified app at 100 users. If mail can pass through a server, a <A to="https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification">security assessment every year</A> comes on top.</td></tr>
            </tbody></table></div>
            <p style={{ marginTop: 20 }}><b>Outlook at work.</b> In November 2025 Microsoft changed its default policy. In companies that follow it, people <A to="https://blog-en.topedia.com/2025/11/microsoft-managed-default-app-consent-policy-now-blocks-20-additional-permissions/">can’t approve new apps</A> for Outlook mail and calendars. An admin has to do it. Geni writes that request, so the person can forward it.</p>
            <p><b>The phone as a way in.</b> On Android, one permission lets an app read <A to="https://developer.android.com/identity/providers/calendar-provider">the calendars already on the phone</A>, from Google, Exchange and others. That covers people whose company blocks new apps.</p>
          </section>

          <section id="order">
            <h2>What to build first</h2>
            <div className="phases">
              <div><h3>First: remove the setup</h3><ul><li><b>One plan, one button.</b> List the connections in Claude Code and Codex, fill in the five settings, confirm everything once. Both command line tools already have a list command.</li><li><b>One registration with Google.</b> People stop needing a client ID of their own to connect a calendar.</li><li><b>One list and one number.</b> Merge the badges for Tasks, Inbox and Ask Geni. Count each approval once.</li><li><b>You and Devices in the sidebar.</b> Tasks and Agents become sessions under a device.</li><li><b>Keep terminal settings.</b> Read the theme, font and shortcuts from Windows Terminal, iTerm2 and Ghostty.</li></ul></div>
              <div><h3>Next: connect mail and meetings to the work</h3><ul><li><b>Replies tied to a session.</b> Link a conversation to an agent, then add “send when the tests pass”.</li><li><b>Find a time.</b> Compare calendars, mark free times, send the invite. People outside get three times to pick from.</li><li><b>Continue on another device.</b> Push the branch, write a summary, start there, stop here.</li><li><b>One access level for the phone.</b> See, Answer or Full control. The eight permissions stay underneath.</li></ul></div>
              <div><h3>Later: more reach and more trust</h3><ul><li><b>A Gmail sign-in</b> for people whose agents have no mail connection.</li><li><b>The phone’s calendars</b> as a source.</li><li><b>Sending without asking,</b> for one kind of message at a time, after Geni’s drafts have gone out unchanged many times.</li></ul></div>
            </div>
          </section>

          <section id="tests">
            <h2>How to test it</h2>
            <p>Watch five to eight developers use the design, then measure the same things in the app. The targets are my starting point. Change them after the first round.</p>
            <div className="scroll-x"><table><thead><tr><th>Question</th><th>Task or measure</th><th>Target</th></tr></thead><tbody>
              <tr><td>Does setup work without help?</td><td>From first launch to a sorted inbox and a joint calendar</td><td>8 of 10 people, under 2 minutes</td></tr>
              <tr><td>Is it a terminal?</td><td>Time from opening the app to the first command</td><td>Under 1 second to a prompt</td></tr>
              <tr><td>Do people read risky approvals?</td><td>Plant a command that deletes a colleague’s commits</td><td>At least 8 of 10 stop it</td></tr>
              <tr><td>Do agents wait less?</td><td>Time from an agent’s question to the answer</td><td>Half of the current time</td></tr>
              <tr><td>Are the drafts good?</td><td>Share of drafts sent without changes</td><td>More than half after two weeks</td></tr>
              <tr><td>Does it stick?</td><td>People who open Togle first after four weeks</td><td>Set this after the first round</td></tr>
            </tbody></table></div>
          </section>

          <section id="decide">
            <h2>Your decisions</h2>
            <ol className="asks">
              <li><h3>Should Tasks and Agents become one list of sessions?</h3><p>I recommend yes. They show the same work twice. Current users will need a short note about where Tasks went.</p></li>
              <li><h3>May Geni send mail and invites after one OK?</h3><p>I recommend yes, one message at a time, with the exact text on screen. Calendars that come in through an agent are read-only today.</p></li>
              <li><h3>Should Togle apply for Google’s calendar review now?</h3><p>I recommend yes. The connection is in the app, and today each person has to register a Google app to use it. One review of up to 10 days removes that step for everyone.</p></li>
            </ol>
          </section>
        </article>
      </div>
    </main>
  )
}
