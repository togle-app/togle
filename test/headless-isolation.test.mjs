import assert from 'node:assert/strict'
import { execFile, spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { createInterface } from 'node:readline'
import { test } from 'node:test'
import { promisify } from 'node:util'

test('Linux agents can use workspaces and attachments while the existing device profile stays private', {
  skip: process.platform !== 'linux' || !process.getuid?.(), timeout: 15_000
}, async t => {
  const { checkHostIsolation, isolatedAgents } = await import('./.build/headless-isolation.mjs')
  try { await checkHostIsolation() }
  catch (error) {
    if (process.env.TOGLE_TEST_ISOLATION === '1') throw error
    t.skip(error.message)
    return
  }

  const fixture = await fs.mkdtemp(path.join(os.tmpdir(), 'togle-isolation-'))
  t.after(() => fs.rm(fixture, { force: true, recursive: true }))
  const profile = path.join(fixture, 'host')
  const bundle = path.join(fixture, 'bundle')
  const workspace = path.join(fixture, 'workspace')
  const attachments = path.join(profile, 'received-attachments')
  await fs.mkdir(attachments, { mode: 0o700, recursive: true })
  await Promise.all([fs.mkdir(bundle), fs.mkdir(workspace)])
  const identity = path.join(profile, 'reach-identity.json')
  const attachment = path.join(attachments, 'sample.txt')
  await Promise.all([
    fs.writeFile(identity, 'existing test device identity', { mode: 0o600 }),
    fs.writeFile(attachment, 'example attachment')
  ])

  const isolation = await isolatedAgents(profile, bundle)
  assert.equal(await isolation.ownsProcess(process.pid), false)
  const script = `
    import fs from 'node:fs/promises';
    import path from 'node:path';
    const [identity, attachment] = process.argv.slice(1);
    const canReadIdentity = await fs.access(identity).then(() => true, () => false);
    const contents = await fs.readFile(attachment, 'utf8');
    await fs.writeFile(path.join(process.cwd(), 'result.txt'), 'workspace written');
    console.log(JSON.stringify({ pid: process.pid, canReadIdentity, contents }));
    process.stdin.resume();
  `
  const [program, ...args] = isolation.wrapCommand([process.execPath, '--input-type=module', '-e', script, identity, attachment])
  const child = spawn(program, args, { cwd: workspace })
  t.after(() => { if (child.exitCode === null) child.kill() })
  const closed = once(child, 'close')
  const lines = createInterface({ input: child.stdout })
  let stderr = ''
  child.stderr.setEncoding('utf8').on('data', data => { stderr += data })
  const line = await Promise.race([once(lines, 'line').then(([value]) => value), closed.then(() => assert.fail(stderr))])
  const { pid, ...result } = JSON.parse(line)
  assert.deepEqual(result, { canReadIdentity: false, contents: 'example attachment' })
  assert.equal(await isolation.ownsProcess(pid), true)
  child.stdin.end()
  assert.deepEqual(await closed, [0, null])
  assert.equal(await fs.readFile(path.join(workspace, 'result.txt'), 'utf8'), 'workspace written')
  assert.equal(await fs.readFile(identity, 'utf8'), 'existing test device identity')

  // Codex discovery and app-server startup inherit the host's current folder.
  const [check, ...checkArgs] = isolation.wrapCommand(['/bin/sh', '-c', 'test ! -r reach-identity.json'])
  await promisify(execFile)(check, checkArgs, { cwd: profile })

  const quote = word => `'${word.replaceAll("'", "'\\''")}'`
  const terminal = isolation.wrapCommand([process.execPath, '-e', 'if (!process.stdin.isTTY || !process.stdout.isTTY) process.exit(1); console.log("terminal ready")'])
  const { stdout } = await promisify(execFile)('/usr/bin/script', ['-qec', terminal.map(quote).join(' '), '/dev/null'], { cwd: workspace })
  assert.match(stdout, /terminal ready/)
})

test('Linux isolation preserves the Claude configuration that holds existing folder approvals', {
  skip: process.platform !== 'linux' || !process.getuid?.(), timeout: 15_000
}, async t => {
  const { checkHostIsolation, isolatedAgents } = await import('./.build/headless-isolation.mjs')
  try { await checkHostIsolation() }
  catch (error) {
    if (process.env.TOGLE_TEST_ISOLATION === '1') throw error
    t.skip(error.message)
    return
  }
  const fixture = await fs.mkdtemp(path.join(os.tmpdir(), 'togle-claude-config-'))
  t.after(() => fs.rm(fixture, { force: true, recursive: true }))
  const home = path.join(fixture, 'home')
  const profile = path.join(fixture, 'host')
  const bundle = path.join(fixture, 'bundle')
  const defaultDirectory = path.join(home, '.claude')
  const customDirectory = path.join(home, 'custom-claude')
  const names = ['HOME', 'CLAUDE_CONFIG_DIR', 'CODEX_HOME']
  const previous = names.map(name => [name, process.env[name]])
  t.after(() => {
    for (const [name, value] of previous) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  })
  process.env.HOME = home
  delete process.env.CLAUDE_CONFIG_DIR
  delete process.env.CODEX_HOME
  await Promise.all([profile, bundle, defaultDirectory, customDirectory].map(folder => fs.mkdir(folder, { recursive: true })))
  const writeConfig = (directory, label) => fs.writeFile(path.join(directory, '.claude.json'), JSON.stringify({ label }))
  await Promise.all([writeConfig(home, 'original approval'), writeConfig(defaultDirectory, 'previous isolated setup'),
    writeConfig(customDirectory, 'custom approval')])
  const script = `
    const { readFileSync } = require('node:fs');
    const { join } = require('node:path');
    const directory = process.env.CLAUDE_CONFIG_DIR || process.env.HOME;
    console.log(JSON.parse(readFileSync(join(directory, '.claude.json'), 'utf8')).label);
  `
  const readConfig = async () => {
    const isolation = await isolatedAgents(profile, bundle)
    const [program, ...args] = isolation.wrapCommand([process.execPath, '-e', script])
    const { stdout } = await promisify(execFile)(program, args, { cwd: home })
    return stdout.trim()
  }
  assert.equal(await readConfig(), 'original approval')
  await fs.rename(path.join(home, '.claude.json'), path.join(home, 'saved-config.json'))
  assert.equal(await readConfig(), 'previous isolated setup')
  await writeConfig(home, 'original approval')
  process.env.CLAUDE_CONFIG_DIR = customDirectory
  assert.equal(await readConfig(), 'custom approval')
})

test('Linux isolates the Claude supervisor state and sockets for each Togle host', {
  skip: process.platform !== 'linux' || !process.getuid?.(), timeout: 15_000
}, async t => {
  const { checkHostIsolation, isolatedAgents } = await import('./.build/headless-isolation.mjs')
  try { await checkHostIsolation() }
  catch (error) {
    if (process.env.TOGLE_TEST_ISOLATION === '1') throw error
    t.skip(error.message)
    return
  }

  const fixture = await fs.mkdtemp(path.join(os.tmpdir(), 'togle-claude-supervisor-'))
  t.after(() => fs.rm(fixture, { force: true, recursive: true }))
  const bundle = path.join(fixture, 'bundle')
  const profile = path.join(fixture, 'host')
  const claudeHome = path.join(fixture, 'claude')
  const prior = process.env.CLAUDE_CONFIG_DIR
  process.env.CLAUDE_CONFIG_DIR = claudeHome
  t.after(() => {
    if (prior === undefined) delete process.env.CLAUDE_CONFIG_DIR
    else process.env.CLAUDE_CONFIG_DIR = prior
  })
  const daemon = path.join(claudeHome, 'daemon')
  const state = path.join(profile, 'agents', 'linux')
  const daemonState = path.join(state, 'claude-daemon')
  const sockets = path.join(state, 'claude-sockets')
  const socketPath = `/tmp/cc-daemon-${process.getuid()}`
  await Promise.all([bundle, daemon, daemonState, sockets].map(folder => fs.mkdir(folder, { mode: 0o700, recursive: true })))
  await Promise.all([
    fs.writeFile(path.join(daemon, 'owner'), 'native Claude'),
    fs.writeFile(path.join(daemonState, 'owner'), 'Togle Claude'),
    fs.writeFile(path.join(sockets, 'owner'), 'Togle socket directory')
  ])

  const isolation = await isolatedAgents(profile, bundle)
  const script = `
    const { readFileSync } = require('node:fs');
    for (const file of process.argv.slice(1)) console.log(readFileSync(file, 'utf8'));
  `
  const [program, ...args] = isolation.wrapCommand([
    process.execPath, '-e', script, path.join(daemon, 'owner'), path.join(socketPath, 'owner')
  ])
  const { stdout } = await promisify(execFile)(program, args, { cwd: fixture })
  assert.equal(stdout, 'Togle Claude\nTogle socket directory\n')
  assert.equal(await fs.readFile(path.join(daemon, 'owner'), 'utf8'), 'native Claude')
})
