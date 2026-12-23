// The answers Geni can give in this design. In the app a model reads the request;
// here a few patterns stand in for it, and anything else says so.
export const SUGGEST = {
  start: ['Set up my inbox and calendar', 'What can you do?', 'Keep my terminal theme'],
  today: ['What did my agents do overnight?', 'Find 30 min with Maya', 'Every weekday at 8, tell me what happened overnight', 'What stops when my laptop sleeps?'],
  inbox: ['Who am I waiting on?', 'Find 30 min with Maya', 'Unsubscribe me from what I never read', 'What did you do today?'],
  calendar: ['Find 30 min with Maya', 'Keep Fridays free after 3', 'Fix the 6 PM overlap', 'Brief me for the design review'],
  session: ['Why did that fail?', 'Run the tests on build-server', 'What stops when my laptop sleeps?', 'Make the text bigger'],
  devices: ['Add a server from my SSH settings', 'Pair my phone', 'What can my phone do?', 'What stops when my laptop sleeps?'],
  settings: ['Switch to light mode', 'What did you do today?', 'Pause Geni']
}
export const suggestions = s => SUGGEST[s.setup.stage !== 'done' ? 'start' : s.desk.view === 'device' ? 'devices' : s.desk.view] ?? SUGGEST.today

const RULES = [
  ['overnight', /overnight|last night|while i (slept|was away)/, t => /every|each/.test(t) ? 'routine' : 'overnight'],
  ['routine', /every (day|weekday|morning|monday|night)|each (day|morning)/],
  ['port', /port 3000|eaddrinuse/],
  ['why', /why.*(fail|error|reject|stop)|explain/],
  ['access', /what can my phone|phone.*(access|permission|allowed)/],
  ['pair', /(pair|add|connect|link).*phone|qr/],
  ['sleep', /laptop sleeps|close.*laptop|laptop.*(sleep|clos)/],
  ['run', /(run|start).*(test|build).*(on|server)|run the tests/],
  ['device', /(add|connect).*(server|staging|device|computer)|ssh settings/],
  ['theme', /(dark|light)( mode| theme)?$|(dark|light) (mode|theme)|switch to (dark|light)/],
  ['look', /keep my terminal|terminal theme/],
  ['font', /font|text (size|bigger)|bigger|smaller/],
  ['owed', /waiting on|who owes|remind|nudge|follow up/],
  ['mute', /newsletter|unsubscribe|mute/],
  ['overlap', /overlap|conflict|release sync/],
  ['brief', /brief|prepare|prep\b|design review/],
  ['free', /(keep|block|hold|no meetings).*(friday|afternoon|free)/],
  ['slots', /(find|book|schedule|arrange|set up).*(min|time|meeting|call)|meet(ing)? with|when.*free/],
  ['reply', /(answer|reply|respond|tell|write).*(maya|sam)/],
  ['log', /what did you do|activity|why did you/],
  ['pause', /pause|stop geni/],
  ['help', /what can you do|help/],
  ['needs', /what needs me|today|catch me up|what.*(first|next)|important/],
  ['outlook', /outlook|microsoft|office 365/],
  ['setup', /set ?up|connect|gmail|account/]
]
export function interpret(text) {
  const t = text.toLowerCase().trim().replace(/[?.!]+$/, '')
  for (const [kind, pattern, refine] of RULES) if (pattern.test(t)) return { kind: refine ? refine(t) : kind, text: t }
  return { kind: 'unknown', text: t }
}
/** What Geni says it is looking at while it works. */
export const LOOKING = {
  mute: 'Counting what you never open', overnight: 'Reading what ran since midnight', slots: 'Comparing your calendars with Maya’s', why: 'Reading the last command', port: 'Checking what uses port 3000',
  owed: 'Looking for messages without an answer', brief: 'Reading EXP-42, mail and your agents', needs: 'Checking agents, mail and calendar', overlap: 'Comparing three calendars',
  outlook: 'Checking your accounts', device: 'Reading your SSH settings', sleep: 'Checking what runs on this laptop', run: 'Checking which computer is free'
}
