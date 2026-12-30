// Runs a command, and names what failed on the page of a GitHub run. The full
// log needs a sign-in, and nobody should have to search it for one test.
//
//   node tests/show-failure.mjs cargo test --locked --workspace
import { spawn } from 'node:child_process'

/** GitHub cuts a note after 4096 signs, and shows ten of them for one step. */
const NOTE = 3900
const NOTES = 9
/** The end of a long output is enough to say why it stopped. */
const KEEP = 4_000_000
const FIRST = 500
const LAST = 1500

/** A test can say a lot before it fails, and the reason stands at the end. */
function short(words) {
  const text = words.trim()
  return text.length <= FIRST + LAST ? text : `${text.slice(0, FIRST)}\n[…]\n${text.slice(-LAST)}`
}

/** Tests of Rust, compiler errors, or else the last lines. */
export function reason(output) {
  const text = output.replace(/\u001b\[[0-9;]*[A-Za-z]/g, '').replace(/\r\n/g, '\n')
  const said = [...text.matchAll(/^---- (.+?) (?:stdout|stderr) ----\n([\s\S]*?)(?=^---- .+ ----$|^failures:$|(?![\s\S]))/gm)]
    .map(([, name, words]) => `${name}\n${short(words)}`)
  // A test that ends its whole program leaves no list.
  const names = [...text.matchAll(/^test (.+) \.\.\. FAILED$/gm)].map(([, name]) => name)
    .filter(name => !said.some(words => words.startsWith(`${name}\n`)))
  const errors = said.length + names.length
    ? []
    : [...text.matchAll(/^error(?:\[E\d+\])?: [\s\S]*?(?=\n\n|(?![\s\S]))/gm)].map(([words]) => short(words))
  const parts = [...said, ...names, ...errors]
  return parts.length ? parts.join('\n\n') : text.trim().split('\n').slice(-40).join('\n')
}

const data = text => text.replace(/%/g, '%25').replace(/\r/g, '%0D').replace(/\n/g, '%0A')
const property = text => data(text).replace(/:/g, '%3A').replace(/,/g, '%2C')

/** What GitHub reads from the output of a step. */
export function notes(title, words) {
  const parts = []
  for (let at = 0; at < words.length && parts.length < NOTES; at += NOTE) parts.push(words.slice(at, at + NOTE))
  return parts.map((part, index) => {
    const count = parts.length > 1 ? ` (${index + 1} of ${parts.length})` : ''
    return `::error title=${property(title + count)}::${data(part)}\n`
  }).join('')
}

function run([program, ...args]) {
  if (!program) throw Error('Name the command to run.')
  const child = spawn(program, args, { stdio: ['inherit', 'pipe', 'pipe'] })
  let said = ''
  for (const [from, to] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
    from.setEncoding('utf8')
    from.on('data', part => {
      to.write(part)
      said = (said + part).slice(-KEEP)
    })
  }
  child.on('error', error => {
    said += `${program} could not start: ${error.message}\n`
    console.error(said)
  })
  child.on('close', (code, signal) => {
    if (code === 0) return
    process.exitCode = code > 0 ? code : 1
    const title = [program, ...args].join(' ').slice(0, 120)
    const words = signal ? `${reason(said)}\n\nThe system ended it with ${signal}.` : reason(said)
    if (process.env.GITHUB_ACTIONS === 'true') process.stdout.write(`\n${notes(title, words || `Exit code ${code}`)}`)
  })
}

if (import.meta.main ?? process.argv[1]?.endsWith('show-failure.mjs')) run(process.argv.slice(2))
