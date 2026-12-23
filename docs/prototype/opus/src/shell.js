// A small pretend shell, so the terminal in this design can be typed in. Nothing leaves the page.
import { get, later, patchShell, startSession } from './store'
import { ask, openGeni } from './geni'

const FILES = {
  storefront: ['README.md', 'locales/', 'package.json', 'src/', 'test/'],
  'api-server': ['migrations/', 'package.json', 'schema.ts', 'src/'],
  home: ['api-server/', 'deploy/', 'storefront/', 'volunteer-site/']
}
const KNOWN = ['git status', 'git log', 'git diff', 'npm test', 'npm run dev', 'npm run build', 'ls', 'clear', 'claude', 'codex', 'ssh build-server', 'cat package.json', 'help']
/** The other computer's name while the shell runs there. */
export const hostOf = shell => shell.host === 'laptop' ? null : get().devices[shell.host]?.name ?? 'build-server'
export const promptOf = shell => hostOf(shell)
  ? [['m', hostOf(shell)], ['b', ' ~']]
  : [['b', shell.cwd === 'home' ? '~/code' : `~/code/${shell.cwd}`], ...(shell.cwd === 'home' ? [] : [['d', ' main']])]

const print = (id, ...lines) => patchShell(id, s => ({ lines: [...s.lines, ...lines].slice(-220) }))
let runs = 0
/** Prints line by line. Ctrl C drops the rest. */
function stream(id, lines, gap = 160, then) {
  const run = ++runs
  const mine = () => get().shells[id]?.run === run
  patchShell(id, { busy: true, run })
  lines.forEach((line, i) => later(gap * (i + 1), () => { if (mine()) print(id, line) }))
  later(gap * (lines.length + 1), () => { if (mine()) { patchShell(id, { busy: false }); then?.(); runAhead(id) } })
}
/** What someone typed while a command ran comes next, one line at a time. */
export function runAhead(id) {
  const { busy, ahead } = get().shells[id]
  if (busy || !ahead.length) return
  patchShell(id, { ahead: ahead.slice(1) })
  enter(id, ahead[0])
  runAhead(id)
}
/** Fish-style: the rest of a command you typed before, or a common one. */
export function ghost(shell, text) {
  if (!text) return ''
  const hit = [...shell.past].reverse().find(x => x.startsWith(text) && x !== text) ?? KNOWN.find(x => x.startsWith(text) && x !== text)
  return hit ? hit.slice(text.length) : ''
}
const near = word => ({ gti: 'git', got: 'git', sl: 'ls', nmp: 'npm', npn: 'npm', cluade: 'claude', claud: 'claude', ks: 'ls', clera: 'clear' })[word]

export function stop(id) {
  const shell = get().shells[id]
  if (shell.busy) { print(id, [['d', '^C']], ...(shell.serving ? [['Server stopped.']] : [])); patchShell(id, { serving: false, busy: false, run: 0, ahead: [] }) }
  else print(id, { prompt: promptOf(shell), text: '^C' })
}
export function enter(id, text) {
  const shell = get().shells[id]
  if (!shell) return
  if (shell.serving) return print(id, [text])
  if (shell.busy) return patchShell(id, { ahead: [...shell.ahead, text] })
  const line = text.trim()
  print(id, { prompt: promptOf(shell), text })
  patchShell(id, s => ({ past: line ? [...s.past, line] : s.past, hint: null }))
  if (!line) return
  if (line === '?') return openGeni()
  if (line.startsWith('?')) return ask(line.slice(1))
  const [command, ...rest] = line.split(/\s+/)
  const args = rest.join(' ')
  if (/^PORT=\d+$/.test(command) && args === 'npm run dev') return serve(id, command.slice(5))
  switch (command) {
    case 'help':
      return print(id, ['This shell is part of the design. Try one of these:'], [['c', '  ls, git status, git log, npm test, npm run dev, npm run build']], [['c', '  claude, codex, ssh build-server, gti status, clear']], ['Start a line with ? to ask Geni, for example ', ['c', '? why did that fail']])
    case 'clear': return patchShell(id, { lines: [] })
    case 'pwd': return print(id, [hostOf(shell) ? '/home/deploy' : shell.cwd === 'home' ? '~/code' : `~/code/${shell.cwd}`])
    case 'echo': return print(id, [args.replace(/^["']|["']$/g, '')])
    case 'date': return print(id, ['Wed Jan 13 09:15:00 2027'])
    case 'ls': case 'll': return print(id, (hostOf(shell) ? ['deploy/', 'storefront/'] : FILES[shell.cwd] ?? []).flatMap(name => [name.endsWith('/') ? ['b', name] : name, '   ']))
    case 'cd': {
      const to = args.replace(/^~\/code\/?/, '').replace(/\/$/, '')
      if (!to || to === '..' || to === '~') return patchShell(id, { cwd: 'home' })
      const name = to.replace(/^\.\.\//, '')
      return FILES[name] ? patchShell(id, { cwd: name }) : print(id, [['r', `cd: no such folder: ${args}`]])
    }
    case 'cat':
      if (args === 'package.json') return print(id, ['{'], ['  "name": ', ['g', `"${shell.cwd}"`], ','], ['  "scripts": { "dev": "vite", "test": "vitest", "build": "vite build" }'], ['}'])
      if (args === 'README.md') return print(id, [['B', '# storefront']], ['The shop, its checkout and the order exports.'], ['Run npm run dev and open http://localhost:3000.'])
      return print(id, [['r', `cat: ${args || 'file name missing'}: no such file`]])
    case 'git': return git(id, args)
    case 'npm': return npm(id, args)
    case 'claude': case 'codex': return stream(id, [[['d', `Starting ${command === 'claude' ? 'Claude Code' : 'Codex'} in ${shell.cwd}`]]], 350, () => startSession({
      title: `${command === 'claude' ? 'Claude Code' : 'Codex'} in ${shell.cwd}`, device: shell.host, project: shell.cwd, agent: command, state: 'idle', line: 'Waiting for a first message', open: true,
      log: [['say', 'Ready. What should I work on?']]
    }))
    case 'ssh':
      if (args !== 'build-server') return print(id, [['r', `ssh: could not find ${args || 'a host name'}`]])
      return stream(id, [['Connected to build-server. This session stays open if your laptop sleeps.']], 500, () => patchShell(id, { host: 'server' }))
    case 'exit': return hostOf(shell) ? (print(id, [`Connection to ${hostOf(shell)} closed.`]), patchShell(id, { host: 'laptop' })) : print(id, ['Close the pane with the × above it.'])
  }
  print(id, [['r', `command not found: ${command}`]])
  const fix = near(command)
  patchShell(id, { failed: { command: line, fix: fix && `${fix} ${args}`.trim() } })
  if (fix) patchShell(id, { hint: { kind: 'typo', text: `Did you mean ${fix} ${args}`.trim() + '?', run: `${fix} ${args}`.trim() } })
}
function git(id, args) {
  if (args.startsWith('status')) return print(id, ['On branch ', ['B', 'main']], ["Your branch is up to date with 'origin/main'."], [''], ['Changes not staged for commit:'], [['r', '  modified:   src/cart/summary.ts']])
  if (args.startsWith('log')) return print(id, [['y', '9b1f0c3'], ' Shorten the cart summary'], [['y', '52e8d17'], ' Retry failed payment webhooks'], [['y', 'c07a4be'], ' Remove the old coupon table'], [['y', '1d93f62'], ' Show delivery dates at checkout'])
  if (args.startsWith('diff')) return print(id, [['B', 'src/cart/summary.ts']], [['r', "- const label = 'Total amount to be paid'"]], [['g', "+ const label = 'Total'"]])
  if (args.startsWith('branch')) return print(id, [['g', '* main']], ['  exp-42-time-zones ', ['d', '(Claude Code works here)']], ['  shorter-labels'])
  print(id, [['r', `git: '${args || 'nothing'}' isn’t part of this design. Try git status.`]])
}
function npm(id, args) {
  if (args === 'test' || args === 'run test') return stream(id, [
    [['d', '> vitest run']], [['g', '✓'], ' test/cart.test.ts ', ['d', '(212 tests) 0.4 s']], [['g', '✓'], ' test/checkout.test.ts ', ['d', '(361 tests) 1.1 s']],
    [['g', '✓'], ' test/payments.test.ts ', ['d', '(284 tests) 0.9 s']], [['g', '✓'], ' test/exports.test.ts ', ['d', '(347 tests) 1.3 s']], [''], [['g', '1,204 passed'], ' in 3.7 s']
  ], 260)
  if (args === 'run build') return stream(id, [[['d', '> vite build']], ['142 modules'], [['g', '✓'], ' Built in 2.1 s']], 420)
  if (args === 'run dev') return stream(id, [[['d', '> vite']], [['r', 'Error: port 3000 is already in use']]], 380, () => patchShell(id, { failed: { command: 'npm run dev', port: true }, hint: { kind: 'port', text: 'Your storefront server uses port 3000. It runs in the pane below.', run: 'PORT=3001 npm run dev', label: 'Use port 3001' } }))
  print(id, [['r', `npm: no script named "${args.replace('run ', '') || 'nothing'}"`]])
}
function serve(id, port) {
  stream(id, [[['d', '> vite']], [['g', '✓'], ' storefront is ready at ', ['c', `http://localhost:${port}`]], [['d', 'Ctrl C stops it']]], 380, () => patchShell(id, { serving: true, busy: true, ahead: [] }))
}
