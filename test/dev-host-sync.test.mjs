import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'

// Exercise the same receiver as SSH, with a disposable Linux home and stand-ins for the native agent and npm.
test('Dev host sync skips unchanged code, waits for work, caches native modules and rolls back failed starts', {
  skip: process.platform !== 'linux' || process.getuid?.() === 0, timeout: 30_000
}, t => {
  const home = mkdtempSync(path.join(os.tmpdir(), 'togle-dev-home-'))
  t.after(() => rmSync(home, { recursive: true, force: true }))
  const bin = path.join(home, '.local/bin')
  const launcher = path.join(bin, 'togle-dev')
  const stage = path.join(home, 'bundle')
  const state = path.join(home, 'running')
  const beta = path.join(bin, 'togle-beta')
  const production = path.join(bin, 'togle')
  mkdirSync(bin, { recursive: true })
  mkdirSync(stage)
  writeFileSync(beta, 'installed beta')
  writeFileSync(production, 'installed stable')
  const program = (file, text) => writeFileSync(file, '#!/bin/sh\nset -eu\n' + text + '\n', { mode: 0o700 })
  program(path.join(bin, 'bwrap'), 'exit 1')
  program(path.join(bin, 'npm'), `
    [ "$1" = ci ] || exit 1
    echo built >> "$HOME/compiles"
    mkdir -p node_modules/node-pty
    touch node_modules/node-pty/index.js`)
  program(path.join(stage, 'togle-dev'), `
    revision=$(cat "$(dirname "$0")/revision")
    case "$1" in
      status) [ -f "$HOME/running" ] && echo "Dev build: $(cat "$HOME/running")" ;;
      dev-handoff)
        if [ -f "$HOME/busy" ]; then exit 75; fi
        rm -f "$HOME/running" ;;
      start)
        [ "$revision" != cccccccccccccccc ] || exit 1
        echo "$revision" > "$HOME/running"
        echo "Dev build: $revision" ;;
      --help|check-isolation) exit 0 ;;
      *) exit 2 ;;
    esac`)
  for (const file of ['package.json', 'package-lock.json']) writeFileSync(path.join(stage, file), '{}')
  const receive = (revision, check = false) => {
    writeFileSync(path.join(stage, 'revision'), revision)
    return spawnSync('sh', [path.resolve(import.meta.dirname, '../scripts/sync-dev-host.sh')], {
      encoding: 'utf8', timeout: 5000,
      env: { HOME: home, PATH: bin + ':' + process.env.PATH, probe: check ? revision : '' },
      input: check ? Buffer.alloc(0) : execFileSync('tar', ['-czf', '-', '-C', stage, '.'])
    })
  }
  const a = 'a'.repeat(16), b = 'b'.repeat(16), c = 'c'.repeat(16)
  assert.equal(receive(a, true).status, 76, 'new host requests a bundle')
  const first = receive(a)
  assert.equal(first.status, 0, first.stderr)
  assert.match(receive(a, true).stdout, /No upload needed/)
  const original = readlinkSync(launcher)
  const busy = path.join(home, 'busy')
  writeFileSync(busy, 'working')
  assert.equal(receive(b).status, 75)
  assert.equal(readlinkSync(launcher), original)
  assert.equal(readFileSync(state, 'utf8').trim(), a)
  rmSync(busy)
  const next = receive(b)
  assert.equal(next.status, 0, next.stderr)
  const current = readlinkSync(launcher)
  assert.notEqual(current, original)
  assert.equal(readFileSync(state, 'utf8').trim(), b)
  assert.equal(receive(c).status, 1)
  assert.equal(readlinkSync(launcher), current)
  assert.equal(readFileSync(state, 'utf8').trim(), b)
  assert.equal(readFileSync(path.join(home, 'compiles'), 'utf8'), 'built\n')
  assert.equal(readFileSync(beta, 'utf8'), 'installed beta')
  assert.equal(readFileSync(production, 'utf8'), 'installed stable')
})
