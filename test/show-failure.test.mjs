import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { notes, reason } from '../native/tests/show-failure.mjs'

const script = path.join(path.dirname(fileURLToPath(import.meta.url)), '../native/tests/show-failure.mjs')

const CARGO = `running 3 tests
test one ... ok
test deep::two ... FAILED
test three ... FAILED

failures:

---- deep::two stdout ----

thread 'deep::two' (12) panicked at src/lib.rs:4:5:
100% wrong, but \u001b[31mred\u001b[0m

---- three stdout ----
Error: No answer

failures:
    deep::two
    three

test result: FAILED. 1 passed; 2 failed; 0 ignored
`

const run = (words, code, github = 'true') => spawnSync(process.execPath, [script, process.execPath, '-e',
  `process.stdout.write(${JSON.stringify(words)}); process.exitCode = ${code}`,
], { encoding: 'utf8', env: { ...process.env, GITHUB_ACTIONS: github } })

test('every failed test comes with its reason and nothing else', () => {
  assert.equal(reason(CARGO), [
    "deep::two\nthread 'deep::two' (12) panicked at src/lib.rs:4:5:\n100% wrong, but red",
    'three\nError: No answer',
  ].join('\n\n'))
  assert.equal(reason(CARGO.replace(/\n/g, '\r\n')), reason(CARGO))
})

test('a long story keeps its start and above all its end', () => {
  const story = `---- long stdout ----\nfirst words\n${'noise\n'.repeat(2000)}the real reason\n\nfailures:\n    long\n`
  const said = reason(story)
  assert.ok(said.startsWith('long\nfirst words') && said.endsWith('the real reason') && said.includes('[…]'))
  assert.ok(said.length < 2100)
})

test('a program that a test ended, an error of the compiler and any other command say something too', () => {
  assert.equal(reason('running 1 test\ntest four ... FAILED\nerror: test failed, to rerun pass `--lib`\n'), 'four')
  assert.equal(reason('Compiling a\nerror[E0382]: borrow of moved value\n  --> src/a.rs:1:2\n\nerror: could not compile `a`\n'),
    'error[E0382]: borrow of moved value\n  --> src/a.rs:1:2\n\nerror: could not compile `a`')
  assert.equal(reason(`${'line\n'.repeat(90)}AssertionError: refused`).split('\n').length, 40)
})

test('GitHub gets whole notes and the exit code stays', () => {
  const failed = run(CARGO, 101)
  assert.equal(failed.status, 101)
  assert.ok(failed.stdout.startsWith(CARGO), 'the output stays as it was')
  const note = failed.stdout.slice(CARGO.length).trim()
  assert.match(note, /^::error title=[^:]+::deep%3A%3Atwo%0A|^::error title=[^:]+::deep::two%0A/)
  assert.ok(note.includes('100%25 wrong') && !note.includes('\n'))
  assert.equal(run(CARGO, 101, '').stdout, CARGO, 'on another computer nothing is added')
  assert.equal(run(CARGO, 0).stdout, CARGO)
  assert.equal(run(CARGO, 0).status, 0)
})

test('a long list is cut into at most nine notes that GitHub shows in full', () => {
  const lines = notes('cargo test', 'x'.repeat(90_000)).trim().split('\n')
  assert.equal(lines.length, 9)
  assert.ok(lines.every(line => line.length < 4096))
  assert.match(lines[8], /^::error title=cargo test \(9 of 9\)::x+$/)
})

test('a program that does not exist is a failure', () => {
  const missing = spawnSync(process.execPath, [script, 'no-such-program-here'], { encoding: 'utf8' })
  assert.equal(missing.status, 1)
  assert.match(missing.stderr, /could not start/)
})
