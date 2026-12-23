// Fictional sample data. The clock stands at 9:15 AM on Wednesday, January 13.
export const NOW = 9 * 60 + 15
export const TODAY = 2
export const DAYS = [
  { short: 'Mon', long: 'Monday', date: 11 },
  { short: 'Tue', long: 'Tuesday', date: 12 },
  { short: 'Wed', long: 'Wednesday', date: 13 },
  { short: 'Thu', long: 'Thursday', date: 14 },
  { short: 'Fri', long: 'Friday', date: 15 }
]

/** 600 -> "10:00 AM". `bare` leaves out AM and PM. */
export function clock(minutes, bare) {
  const hour = Math.floor(minutes / 60)
  const text = `${hour % 12 || 12}:${String(minutes % 60).padStart(2, '0')}`
  return bare ? text : `${text} ${hour < 12 ? 'AM' : 'PM'}`
}
export function range(start, length) {
  const end = start + length
  const same = start < 720 === end < 720
  return `${clock(start, same)} to ${clock(end)}`
}
export function ago(minutes) {
  if (minutes < 60) return `${minutes} min`
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return rest ? `${hours} h ${rest} min` : `${hours} h`
}
export const plural = (n, one, many = one + 's') => `${n} ${n === 1 ? one : many}`
export const heading = n => n ? `${plural(n, 'thing needs', 'things need')} you` : 'Nothing needs you'

// ---- You: these follow the person to every device ----
export const ACCOUNTS = {
  work: { id: 'work', name: 'Work', detail: 'Google Workspace' },
  personal: { id: 'personal', name: 'Personal', detail: 'Google' }
}

// ---- Devices: sessions, schedules and plan limits live here ----
export const DEVICES = {
  laptop: {
    id: 'laptop', name: 'Work laptop', icon: 'monitor', kind: 'computer', os: 'Windows 11', note: 'This computer', here: true,
    plans: [
      { agent: 'claude', name: 'Claude Code', account: 'Work', left: 62, resets: 'resets 11:40 AM' },
      { agent: 'codex', name: 'Codex', account: 'Work', left: 81, resets: 'resets Monday' },
      { agent: 'codex', name: 'Codex', account: 'Personal', left: 44, resets: 'resets Friday' }
    ],
    schedules: []
  },
  mac: {
    id: 'mac', name: 'Office Mac', icon: 'monitor', kind: 'computer', os: 'macOS', note: 'Online',
    plans: [{ agent: 'claude', name: 'Claude Code', account: 'Work', left: 62, resets: 'resets 11:40 AM', shared: true }],
    schedules: []
  },
  server: {
    id: 'server', name: 'build-server', icon: 'server', kind: 'server', os: 'Ubuntu 24.04', note: 'Always on',
    plans: [
      { agent: 'claude', name: 'Claude Code', account: 'Work', left: 62, resets: 'resets 11:40 AM', shared: true },
      { agent: 'codex', name: 'Codex', account: 'Work', left: 81, resets: 'resets Monday', shared: true }
    ],
    schedules: [
      { id: 'geni', title: 'Check mail and calendar for you', when: '9 AM, 12 PM and 4 PM', next: 'Next at 12:00 PM', geni: true, on: true },
      { id: 'deps', title: 'Dependency check', when: 'Weekdays at 1 PM', next: 'Next at 1:00 PM', at: 780, agent: 'codex', on: true },
      { id: 'nightly', title: 'Nightly tests', when: 'Every night at 2 AM', next: '1,204 passed last night', agent: 'claude', on: true }
    ]
  }
}
// Names in the SSH settings that Togle has not added yet.
export const SSH = ['staging', 'old-nas']

const DIFF_EXPORTS = [
  { file: 'src/exports/zone.ts', add: 3, cut: 1, lines: [
    [' ', 38, 'export function zoneFor(workspace: Workspace) {'],
    ['-', 39, '  return workspace.timeZone'],
    ['+', 39, '  // Older workspaces have no zone. UTC keeps their dates stable.'],
    ['+', 40, "  return workspace.timeZone ?? 'UTC'"],
    [' ', 41, '}'],
    ['+', 42, '']
  ] },
  { file: 'src/exports/csv.ts', add: 1, cut: 1, lines: [
    [' ', 111, 'for (const order of orders) {'],
    ['-', 112, '  row.date = formatDate(order.createdAt)'],
    ['+', 112, '  row.date = formatDate(order.createdAt, zoneFor(order.workspace))'],
    [' ', 113, '  rows.push(row)']
  ] },
  { file: 'test/exports/zone.test.ts', add: 48, cut: 0, more: 44, lines: [
    ['+', 1, "test.each(ZONES)('keeps the order date in %s', zone => {"],
    ['+', 2, '  const file = exportCsv(orderAt(midnight), { zone })'],
    ['+', 3, "  expect(file.rows[0].date).toBe('2027-01-12')"],
    ['+', 4, '})']
  ] }
]

export const SESSIONS = {
  exports: {
    id: 'exports', device: 'laptop', project: 'storefront', branch: 'exp-42-time-zones', agent: 'claude', account: 'Work',
    title: 'Fix time zones in CSV exports', ref: 'EXP-42', state: 'working', since: 514, line: 'Testing exports with no workspace time zone',
    tests: { pass: 47, total: 48 }, diff: DIFF_EXPORTS,
    log: [
      ['you', 'Fix EXP-42. Exports should use the workspace time zone, and UTC when none is set.'],
      ['tool', 'Read(src/exports/csv.ts)', '184 lines'],
      ['say', 'The export reads the server’s time zone, so orders near midnight land on the wrong day.'],
      ['tool', 'Update(src/exports/zone.ts)', '3 additions, 1 removal'],
      ['diff', [['-', 39, 'return workspace.timeZone'], ['+', 40, "return workspace.timeZone ?? 'UTC'"]]],
      ['tool', 'Update(src/exports/csv.ts)', '1 addition, 1 removal'],
      ['tool', 'Write(test/exports/zone.test.ts)', '48 cases across 12 time zones'],
      ['tests', 'Bash(npm test -- exports)']
    ]
  },
  status: {
    id: 'status', device: 'laptop', project: 'api-server', branch: 'order-status', agent: 'codex', account: 'Work',
    title: 'Add the status column', state: 'waiting', since: 530, stopped: 548, line: 'Wants to run a database migration',
    diff: [
      { file: 'migrations/014_order_status.ts', add: 9, cut: 0, more: 3, lines: [
        ['+', 1, 'export async function up(db: Database) {'],
        ['+', 2, "  await db.alterTable('orders').addColumn('status', 'text')"],
        ['+', 3, '}'],
        ['+', 4, 'export async function down(db: Database) {'],
        ['+', 5, "  await db.alterTable('orders').dropColumn('status')"],
        ['+', 6, '}']
      ] },
      { file: 'src/orders.ts', add: 4, cut: 1, lines: [
        [' ', 21, 'export function toOrder(row: OrderRow): Order {'],
        ['-', 22, '  return { id: row.id, total: row.total }'],
        ['+', 22, '  return {'],
        ['+', 23, '    id: row.id, total: row.total,'],
        ['+', 24, "    status: row.status ?? 'open'"],
        ['+', 25, '  }'],
        [' ', 26, '}']
      ] }
    ],
    log: [
      ['you', 'Add a status column to orders and return it from the API.'],
      ['tool', 'Read schema.ts, orders.ts'],
      ['tool', 'Edited migrations/014_order_status.ts', '9 additions'],
      ['tool', 'Edited src/orders.ts', '4 additions, 1 removal'],
      ['ask', 'npm run migrate', 'The API tests need the new column.']
    ]
  },
  dark: {
    id: 'dark', device: 'laptop', project: 'volunteer-site', branch: 'dark-mode', agent: 'codex', account: 'Personal',
    title: 'Review dark mode on the volunteer site', ref: '#18', state: 'working', since: 538, line: 'Checking the sign-up page',
    diff: [],
    log: [
      ['you', 'Review #18. Check every page in dark mode, on a phone and on a laptop.'],
      ['tool', 'Read styles/theme.css', '96 lines'],
      ['tool', 'Opened / in dark mode at 390 and 1280 px'],
      ['say', 'The home page and the events page are fine. Checking the sign-up page now.']
    ]
  },
  translations: {
    id: 'translations', device: 'mac', project: 'storefront', branch: 'shorter-labels', agent: 'claude', account: 'Work',
    title: 'Review storefront translations', state: 'review', since: 485, ended: 532, line: '28 labels shortened in 3 files',
    diff: [
      { file: 'locales/de.json', add: 10, cut: 10, more: 18, lines: [
        ['-', 14, '"cart.checkout": "Weiter zur Kasse gehen"'],
        ['+', 14, '"cart.checkout": "Zur Kasse"']
      ] },
      { file: 'locales/es.json', add: 9, cut: 9, more: 16, lines: [
        ['-', 14, '"cart.checkout": "Continuar con el pago"'],
        ['+', 14, '"cart.checkout": "Ir a pagar"']
      ] },
      { file: 'locales/fr.json', add: 9, cut: 9, more: 16, lines: [
        ['-', 14, '"cart.add": "Ajouter à votre panier d’achat"'],
        ['+', 14, '"cart.add": "Ajouter au panier"']
      ] }
    ],
    log: [
      ['you', 'Some German, Spanish and French buttons wrap at checkout. Shorten the labels and check the layout.'],
      ['tool', 'Read(locales/de.json, es.json, fr.json)', '3 files'],
      ['tool', 'Update(locales)', '28 additions, 28 removals'],
      ['say', '28 labels are shorter. No button wraps at 320, 768 or 1280 px.']
    ]
  },
  release: {
    id: 'release', device: 'server', project: 'deploy', branch: 'release', agent: 'claude', account: 'Work',
    title: 'Release checklist', state: 'waiting', since: 500, stopped: 542, line: 'Wants to overwrite the release branch',
    diff: [],
    log: [
      ['you', 'Work through the release checklist for version 2.14.'],
      ['tool', 'Read(RELEASE.md)', '7 steps'],
      ['tool', 'Bash(npm run build)', 'Built in 48 s'],
      ['tool', 'Bash(git push origin release)', 'Rejected: the branch on GitHub has 2 commits you don’t have'],
      ['ask', 'git push --force origin release', 'The normal push was rejected.']
    ]
  }
}

export const TODOS = [
  { id: 'notes', title: 'Write the release notes', project: 'storefront', device: 'laptop', agent: 'claude', why: 'The branch is on this computer.' },
  { id: 'onboarding', title: 'Review the onboarding copy', project: 'storefront', device: 'mac', agent: 'claude', why: 'Office Mac has nothing running.' },
  { id: 'dinner', title: 'Pick a place for the team dinner' }
]

// ---- One list of everything that needs a person ----
export const QUEUE = [
  { id: 'push', kind: 'approval', session: 'release' },
  { id: 'migrate', kind: 'approval', session: 'status' },
  { id: 'maya', kind: 'reply', thread: 'maya' },
  { id: 'translations', kind: 'review', session: 'translations' },
  { id: 'overlap', kind: 'overlap', events: ['release-sync', 'volunteer'] },
  { id: 'sam', kind: 'reply', thread: 'sam' }
]
export const APPROVALS = {
  push: {
    title: 'Claude Code wants to overwrite the release branch', risk: true,
    command: 'git push --force origin release',
    means: 'Leo pushed 2 commits to this branch this morning. This command deletes them from GitHub.',
    commits: [['a41c9e2', 'Pin the image digest', 'Leo, 8:47 AM'], ['77be013', 'Raise the health check timeout', 'Leo, 8:41 AM']],
    choices: [
      { id: 'safe', label: 'Pull Leo’s commits, then push', main: true },
      { id: 'deny', label: 'Don’t push' },
      { id: 'allow', label: 'Overwrite', danger: true, sure: 'Delete Leo’s 2 commits' }
    ]
  },
  migrate: {
    title: 'Codex wants to change your local database',
    command: 'npm run migrate',
    means: 'Adds an empty status column to orders on this computer. You can reverse it with npm run migrate:undo. Production stays as it is.',
    choices: [
      { id: 'allow', label: 'Allow', main: true },
      { id: 'always', label: 'Always allow here', hint: 'Local migrations in api-server' },
      { id: 'deny', label: 'Don’t allow' }
    ]
  }
}

// ---- Mail and messages: one conversation per person and topic, across accounts ----
export const GROUPS = [
  { id: 'you', name: 'Your turn' },
  { id: 'geni', name: 'Geni is working on it' },
  { id: 'them', name: 'Waiting on others' },
  { id: 'fyi', name: 'Worth knowing' }
]
export const THREADS = {
  maya: {
    id: 'maya', group: 'you', from: 'Maya', account: 'work', via: 'email', subject: 'Can the export ship on Friday?',
    gist: 'Needs a yes or no before a 3 PM customer call.', due: 'by 3 PM', at: '8:41 AM',
    also: [{ via: 'slack', name: '#exports' }, { via: 'jira', name: 'EXP-42' }],
    messages: [
      { from: 'Maya', at: '8:41 AM', via: 'email', text: 'Can we ship the CSV export on Friday? I have a customer call at 3 PM and need to give them a date. Are the date checks done?' },
      { from: 'Maya', at: '8:55 AM', via: 'slack', text: 'One more thing: which time zone will the files use?' }
    ],
    drafts: {
      tests: 'Yes, the export can ship on Friday. All 48 date checks pass, and Nina has held the release window from 1 to 3 PM.\n\nFiles use the workspace time zone, or UTC when none is set.',
      now: 'Friday looks good. 47 of 48 date checks pass and the last one is running. I’ll confirm before your 3 PM call.\n\nFiles will use the workspace time zone, or UTC when none is set.'
    },
    facts: [{ session: 'exports' }, { event: 'window', text: 'Release window, Friday 1 to 3 PM' }, { file: 'src/exports/zone.ts' }],
    waits: true
  },
  sam: {
    id: 'sam', group: 'you', from: 'Sam', account: 'personal', via: 'email', subject: 'Head count for the volunteer dinner',
    gist: 'Needs the number by 6 PM to book the room.', due: 'by 6 PM', at: '8:30 AM', also: [],
    messages: [{ from: 'Sam', at: '8:30 AM', via: 'email', text: 'Hi! The restaurant wants a final number by 6 PM today. How many of us are coming?' }],
    drafts: { now: 'Hi Sam, please book for 18. 14 people said yes and 4 haven’t answered yet, so that leaves room for everyone.' },
    facts: [{ text: 'RSVP sheet: 14 yes, 4 open', icon: 'todo' }]
  },
  ana: {
    id: 'ana', group: 'geni', from: 'Ana', account: 'work', via: 'email', subject: 'Corrected sample for two customers',
    gist: 'You asked for a sample at 8:20. Claude Code is making it.', at: '8:12 AM', also: [],
    messages: [
      { from: 'Ana', at: '8:12 AM', via: 'email', text: 'Two customers saw order dates one day off. Can we send them a corrected sample before the rollout?' },
      { from: 'You to Geni', at: '8:20 AM', note: true, text: 'Make a sample from my branch and draft a reply.' }
    ],
    status: 'Claude Code is exporting the two orders from your branch. The reply comes to you before it goes out.', session: 'exports'
  },
  nina: {
    id: 'nina', group: 'geni', from: 'Nina', account: 'work', via: 'email', subject: 'Friday release window',
    gist: 'You approved a reply. It goes out when the tests pass.', at: 'Yesterday', also: [], when: 'tests',
    messages: [{ from: 'Nina', at: 'Yesterday, 4:20 PM', via: 'email', text: 'Friday’s window is yours, 1 to 3 PM. Please send me the test result before the final sign-off.' }],
    held: 'Hi Nina, all 48 export date checks pass. We’re ready for the Friday window.'
  },
  leo: {
    id: 'leo', group: 'them', from: 'Leo', account: 'work', via: 'github', subject: 'Review of pull request #212',
    gist: 'You asked yesterday at 4 PM. No answer yet.', at: 'Yesterday', also: [],
    messages: [{ from: 'You', at: 'Yesterday, 4:02 PM', via: 'github', text: 'Could you review #212? It changes how sign-in handles expired links.' }],
    drafts: { now: 'Hi Leo, could you look at #212 today? I’d like to merge it before Friday’s release.' }, nudge: true, facts: []
  },
  harbor: {
    id: 'harbor', group: 'them', from: 'Harbor Room', account: 'personal', via: 'email', subject: 'Quote for a private room',
    gist: 'You asked on Monday. No answer yet.', at: 'Monday', also: [],
    messages: [{ from: 'You', at: 'Monday, 9:10 AM', via: 'email', text: 'Hello, do you have a private room for 14 people on a Friday evening in February?' }],
    drafts: { now: 'Hello, I’m checking in on my question from Monday. Is a private room for 14 people available on a Friday in February?' }, nudge: true, facts: []
  },
  build: {
    id: 'build', group: 'fyi', from: 'Build digest', account: 'work', via: 'github', subject: 'All checks passed on main', gist: '12 merges since yesterday morning.', at: '7:00 AM', also: [],
    messages: [{ from: 'Build digest', at: '7:00 AM', via: 'github', text: 'All checks passed on main. 12 pull requests merged since yesterday morning.' }]
  },
  oncall: {
    id: 'oncall', group: 'fyi', from: 'On-call', account: 'work', via: 'slack', subject: 'Quiet night', gist: 'No pages. The next handover is Thursday.', at: '7:30 AM', also: [],
    messages: [{ from: 'On-call', at: '7:30 AM', via: 'slack', text: 'No pages last night. The next handover is Thursday at 10 AM.' }]
  },
  train: {
    id: 'train', group: 'fyi', from: 'Train tickets', account: 'personal', via: 'email', subject: 'Your trip on February 6', gist: 'Seat 42, coach 7.', at: 'Yesterday', also: [],
    messages: [{ from: 'Train tickets', at: 'Yesterday, 7:45 PM', via: 'email', text: 'Your booking for February 6 is confirmed. Coach 7, seat 42.' }]
  }
}
export const FYI_MORE = 11

// ---- Calendar: every account in one place ----
export const EVENTS = [
  { id: 'planning', day: 0, start: 570, len: 45, title: 'Weekly planning', account: 'work' },
  { id: 'leo', day: 0, start: 840, len: 30, title: 'Leo, one to one', account: 'work' },
  { id: 'dentist', day: 1, start: 510, len: 45, title: 'Dentist', account: 'personal' },
  { id: 'sync', day: 1, start: 900, len: 30, title: 'Export sync', account: 'work', with: ['Maya', 'Leo'], notes: true },
  { id: 'design', day: 2, start: 600, len: 30, title: 'Export design review', account: 'work', with: ['Maya', 'Leo', 'Nina'], brief: true },
  { id: 'standup', day: 2, start: 690, len: 15, title: 'Platform stand-up', account: 'work', with: ['Leo', 'Nina'] },
  { id: 'release-sync', day: 2, start: 1080, len: 30, title: 'Release sync', account: 'work', with: ['Leo', 'Nina'] },
  { id: 'volunteer', day: 2, start: 1080, len: 25, title: 'Volunteer planning', account: 'personal', with: ['Sam'] },
  { id: 'sprint', day: 3, start: 570, len: 45, title: 'Sprint planning', account: 'work' },
  { id: 'standup-thu', day: 3, start: 690, len: 15, title: 'Platform stand-up', account: 'work' },
  { id: 'interview', day: 3, start: 840, len: 60, title: 'Interview panel', account: 'work' },
  { id: 'bike', day: 3, start: 1050, len: 30, title: 'Pick up the bike', account: 'personal' },
  { id: 'standup-fri', day: 4, start: 690, len: 15, title: 'Platform stand-up', account: 'work' },
  { id: 'window', day: 4, start: 780, len: 120, title: 'Release window', account: 'work', with: ['Nina'] }
]
// Geni can compare calendars with colleagues. Sam is outside the company, so Geni offers times by mail.
export const PEOPLE = {
  Maya: {
    account: 'work', calendar: true, title: 'Export: decide on Friday', note: 'Decide if the CSV export ships on Friday, and who tells the two customers.',
    slots: [{ day: 2, start: 840, why: 'Before Maya’s 3 PM customer call' }, { day: 3, start: 630, why: 'Right after sprint planning' }, { day: 4, start: 570, why: 'Before the release window at 1 PM' }]
  },
  Leo: {
    account: 'work', calendar: true, title: 'Pull request #212', note: 'Go through the change to expired sign-in links, so it can merge before Friday’s release.',
    slots: [{ day: 2, start: 630, why: 'Right after the design review' }, { day: 3, start: 780, why: 'Before your interview panel at 2 PM' }, { day: 4, start: 600, why: 'Before the platform stand-up' }]
  },
  Nina: {
    account: 'work', calendar: true, title: 'Friday’s release', note: 'Go through the steps for the window on Friday, 1 to 3 PM.',
    slots: [{ day: 2, start: 810, why: 'Nina is free until 3 PM' }, { day: 3, start: 630, why: 'Right after sprint planning' }, { day: 4, start: 570, why: 'Before the release window at 1 PM' }]
  },
  Sam: {
    account: 'personal', about: 'go over the volunteer dinner',
    slots: [{ day: 2, start: 1020, why: 'Before Volunteer planning' }, { day: 3, start: 990, why: 'Before you pick up the bike' }, { day: 4, start: 1020, why: 'Nothing after it' }]
  }
}
export const LENGTHS = [[15, '15 minutes'], [30, '30 minutes'], [45, '45 minutes'], [60, '1 hour']]
export const BRIEF = {
  decide: 'Can the CSV export ship on Friday?',
  since: [
    { text: 'Exports now fall back to UTC when a workspace has no time zone.', from: 'Claude Code', session: 'exports' },
    { text: 'Nina held the release window for Friday, 1 to 3 PM.', from: 'Nina, email', thread: 'nina' },
    { text: 'Two customers saw order dates one day off.', from: 'Ana, email', thread: 'ana' }
  ],
  open: 'Who tells the two customers?'
}

// ---- What Geni did without asking, with the reason and a way back ----
export const LOG = [
  { id: 'filed', part: 'inbox', at: '8:02 AM', text: 'Filed 14 messages under Worth knowing', why: 'Newsletters and build alerts. You left the last 20 from these senders unread.', undo: 'From now on, mail from these senders stays in your list.' },
  { id: 'brief', part: 'calendar', at: '8:05 AM', text: 'Wrote the brief for Export design review', why: 'You asked for a brief before each work meeting.', open: 'design' },
  { id: 'reads', at: 'Since 8 AM', text: 'Let agents read files and run tests 23 times', why: 'Your rule: commands that only read or test need no approval.', undo: 'Geni will ask before every command.' },
  { id: 'night', part: 'server', at: '2:10 AM', text: 'Nightly tests passed on build-server, 1,204 of 1,204', why: 'Scheduled every night at 2 AM.' }
]

// ---- First launch ----
export const FOUND = [
  { icon: 'claude', name: 'Claude Code' },
  { icon: 'codex', name: 'Codex, 2 accounts' },
  { icon: 'folder', name: '6 projects' },
  { icon: 'server', name: '2 computers over SSH' },
  { icon: 'terminal', name: 'Windows Terminal' }
]
export const PLAN = [
  { id: 'agents', icon: 'bot', title: 'Agents', parts: ['Use Claude Code and Codex with your current sign-ins.'], done: '3 open sessions are in the sidebar.' },
  { id: 'look', icon: 'terminal', title: 'Terminal', parts: ['Keep your Windows Terminal ', { pick: 'look', options: ['theme, font and shortcuts', 'theme and font', 'shortcuts'] }, '.'], done: 'It looks and types like before.' },
  { id: 'server', icon: 'server', title: 'Other computers', parts: ['Add build-server and Office Mac. Run checks on ', { pick: 'where', options: ['build-server', 'this laptop'] }, '.'], done: 'Both added, with 2 more sessions.' },
  { id: 'inbox', icon: 'inbox', title: 'Inbox', parts: ['Check mail, Slack and GitHub ', { pick: 'checks', options: ['at 9, 12 and 4', 'every hour', 'when I open Togle'] }, '. Draft replies, ', { pick: 'send', options: ['ask before sending', 'never send'] }, '.'], done: '2 people are waiting for an answer.' },
  { id: 'calendar', icon: 'calendar', title: 'Calendar', parts: ['Show Work and Personal together. Write a brief ', { pick: 'brief', options: ['before work meetings', 'before every meeting', 'when I ask'] }, '.'], done: 'Your next meeting is at 10:00.' }
]

// Shown when someone asks how Geni reaches an account.
export const REACH = [
  ['Work mail, Work calendar, Slack, Jira', 'Already connected in Claude Code'],
  ['Personal mail, GitHub', 'Already connected in Codex'],
  ['Personal calendar', 'Needs one Google sign-in'],
  ['build-server, Office Mac', 'Your SSH key. Togle installs a small host there.'],
  ['Checks', 'Use your Codex Work plan, in your time zone']
]
export const STEPS = [
  { id: 'start', name: 'First launch', before: 'Five settings and a confirmation for each service.', now: 'A working terminal, and one plan from Geni that needs one OK.', hint: 'Press Set up, or type ls first.' },
  { id: 'today', name: 'Today', before: 'Three badges. One approval can count in two.', now: 'One list and one number. Stopped agents come first.', hint: 'J and K move. Enter presses the main button.' },
  { id: 'inbox', name: 'Inbox', before: 'One chat per service and account.', now: 'One list for all accounts. Drafts know what your agents are doing.', hint: 'Approve Maya’s answer. It waits for the tests.' },
  { id: 'calendar', name: 'Calendar', before: 'Calendars set up one by one, some read-only.', now: 'Work and Personal share one calendar. Geni marks free times on it.', hint: 'Press Find a time, then change the person or the length.' },
  { id: 'terminal', name: 'Terminal', before: 'The same work listed under Tasks and Agents.', now: 'A session is a terminal. Chat and Changes show the same session.', hint: 'Type npm run dev on the right.' },
  { id: 'devices', name: 'Devices', before: 'Every service asked where to run.', now: 'Sessions and schedules belong to a device. Mail and calendar follow you.', hint: 'Continue the agents on build-server.' },
  { id: 'phone', name: 'Phone', before: 'Eight permissions for one phone.', now: 'One access level, and the same list as the desktop.', hint: 'Answer something here. It leaves both lists.' }
]
