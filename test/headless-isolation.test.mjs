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

test('two server profiles use the same workspace but keep logins and daemon ownership separate', {
  skip: process.platform !== 'linux' || !process.getuid?.(), timeout: 35_000
}, async t => {
  const { checkHostIsolation, isolatedAgents } = await import('./.build/headless-isolation.mjs')
  try { await checkHostIsolation() }
  catch (error) {
    if (process.env.TOGLE_TEST_ISOLATION === '1') throw error
    t.skip(error.message)
    return
  }
  const root = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), 'togle-accounts-')))
  t.after(() => fs.rm(root, { recursive: true, force: true }))
  const home = path.join(root, 'home')
  const profile = path.join(home, '.config/togle-beta/host')
  const bundle = path.join(root, 'bundle')
  const workspace = path.join(home, 'project')
  const program = path.join(profile, 'agents/agent-programs/codex')
  const defaults = [path.join(home, '.codex/auth.json'), path.join(home, '.claude/.credentials.json'),
    path.join(home, '.claude.json'), path.join(profile, 'agents/linux/codex-daemon/state'), path.join(profile, 'reach-identity.json')]
  const accounts = ['codex', 'codex', 'claude'].map((agent, i) => {
    const id = agent + '-p-' + String(i + 1).repeat(20)
    return { id, agent, name: 'Account ' + i, directory: path.join(profile, 'profiles', id, 'config') }
  })
  const previous = ['HOME', 'CLAUDE_CONFIG_DIR', 'CODEX_HOME'].map(name => [name, process.env[name]])
  t.after(() => {
    for (const [name, value] of previous) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  })
  process.env.HOME = home
  delete process.env.CLAUDE_CONFIG_DIR
  delete process.env.CODEX_HOME
  const markers = accounts.map(account => path.join(account.directory, 'session'))
  for (const directory of [bundle, workspace, ...[...defaults, ...markers, program].map(file => path.dirname(file))]) {
    await fs.mkdir(directory, { recursive: true, mode: 0o700 })
  }
  for (const file of defaults) await fs.writeFile(file, 'original')
  await fs.writeFile(program, 'shared binary')
  for (const [i, file] of markers.entries()) await fs.writeFile(file, accounts[i].id)
  await assert.rejects(isolatedAgents(profile, bundle, { ...accounts[0], directory: accounts[1].directory }), /Invalid server/)
  const native = await isolatedAgents(profile, bundle)
  const sandboxes = await Promise.all(accounts.map(account => isolatedAgents(profile, bundle, account)))
  const script = `
    import assert from 'node:assert/strict'
    import fs from 'node:fs/promises'
    import path from 'node:path'
    const { agent, id, hidden, program } = JSON.parse(process.argv[1])
    const dir = agent === 'codex' ? process.env.CODEX_HOME : process.env.CLAUDE_CONFIG_DIR
    assert.equal(await fs.readFile(path.join(dir, 'session'), 'utf8'), id)
    for (const file of hidden) {
      const data = await fs.readFile(file, 'utf8').catch(() => '')
      assert.equal(data, '', file)
    }
    assert.equal(await fs.readFile(program, 'utf8'), 'shared binary')
    await assert.rejects(fs.appendFile(program, 'changed'))
    await fs.writeFile(path.join(dir, 'login'), id)
    await fs.appendFile('results', id + '\\n')
    console.log(process.pid)
    process.stdin.resume()
  `
  for (const [i, account] of accounts.entries()) {
    const hidden = [...defaults, ...markers.filter((_, j) => i !== j)]
    const args = [process.execPath, '--input-type=module', '-e', script, JSON.stringify({ ...account, program, hidden })]
    const [executable, ...command] = sandboxes[i].wrapCommand(args)
    const child = spawn(executable, command, { cwd: workspace })
    t.after(() => { if (child.exitCode === null) child.kill() })
    let stderr = ''
    child.stderr.setEncoding('utf8').on('data', data => { stderr += data })
    const closed = once(child, 'close')
    const lines = createInterface({ input: child.stdout })
    const pid = await Promise.race([once(lines, 'line').then(([line]) => Number(line)), closed.then(() => assert.fail(stderr))])
    for (const [j, isolation] of [...sandboxes, native].entries()) assert.equal(await isolation.ownsProcess(pid), i === j)
    child.stdin.end()
    assert.deepEqual(await closed, [0, null])
    assert.equal(await fs.readFile(path.join(account.directory, 'login'), 'utf8'), account.id)
  }
  assert.deepEqual((await fs.readFile(path.join(workspace, 'results'), 'utf8')).trim().split('\n'), accounts.map(a => a.id))
  for (const file of defaults) assert.equal(await fs.readFile(file, 'utf8'), 'original')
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
