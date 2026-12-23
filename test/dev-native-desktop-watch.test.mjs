import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { test } from 'node:test'
import { watchNativeDesktop, windowsWatchCommand } from '../scripts/dev-native-desktop-watch.mjs'

async function until(probe) {
  const deadline = Date.now() + 6000
  while (Date.now() < deadline) {
    if (await probe()) return
    await delay(25)
  }
  assert.fail('The Native Dev watcher did not reach the expected state.')
}

test('Native Dev watches source saves and replaces only its own clean window after a successful build', { timeout: 15_000 }, async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'togle-desktop-watch-'))
  const controller = new AbortController()
  const target = path.join(root, 'native', 'target')
  const artifact = path.join(target, 'client')
  const windows = []
  const hold = Promise.withResolvers()
  const warm = Promise.withResolvers()
  const prepared = []
  let builds = 0, activeBuilds = 0, maxBuilds = 0, fail = false, running, repeat = false
  try {
    for (const folder of ['native/.cargo', 'native/android-replay/vendor/eframe/src', 'build',
      'mobile/android/app/src/main/assets/fonts', 'mobile/assets/icons', 'src/main/runners', 'src/main/geni/skills',
      ...['ghostty', 'host', 'reach', 'session', 'terminal'].map(crate => 'native/' + crate + '/src')]) {
      await mkdir(path.join(root, folder), { recursive: true })
    }
    const source = path.join(root, 'native', 'terminal', 'src')
    await mkdir(path.join(source, 'bin'))
    await writeFile(path.join(source, 'unchanged.rs'), 'original')
    running = watchNativeDesktop({
      root, target, signal: controller.signal, files: { client: artifact },
      async build() {
        const build = ++builds
        activeBuilds++
        maxBuilds = Math.max(maxBuilds, activeBuilds)
        try {
          if (build === 3) await hold.promise
          if (fail) throw Error('fixture compilation failed')
          await writeFile(artifact, repeat ? '4' : String(build))
        } finally {
          activeBuilds--
        }
      },
      async prepare(directory, reload) {
        assert.equal(reload, path.join(directory, 'reload'))
        const value = await readFile(path.join(directory, 'client'), 'utf8')
        prepared.push(value)
        if (value === '4') await warm.promise
        if (value === '7') throw Error('fixture could not start')
      },
      async launch(directory, reload) {
        const closed = Promise.withResolvers()
        await writeFile(reload + '.owner', '')
        windows.push({ directory, reload, closed })
        return closed.promise
      }
    })
    await until(() => windows.length === 1)
    const initial = windows[0]
    assert.equal(await readFile(path.join(initial.directory, 'client'), 'utf8'), '1')
    await writeFile(path.join(source, 'unchanged.rs'), 'original')
    await writeFile(path.join(source, 'bin', 'preview.rs'), 'preview only')
    await writeFile(path.join(source, '.edit.tmp'), 'a temp file')
    await writeFile(path.join(target, 'noise.rs'), 'generated output')
    await delay(550)
    assert.equal(builds, 1, 'no-op saves and preview changes must not even start a desktop build')

    fail = true
    await Promise.all(['frame.rs', 'styles.rs', 'actions.rs'].map(name => writeFile(path.join(source, name), 'save')))
    await until(() => builds === 2 && activeBuilds === 0)
    assert.equal(windows.length, 1)
    assert.equal(existsSync(initial.reload), false)
    assert.equal(await readFile(path.join(initial.directory, 'client'), 'utf8'), '1')

    fail = false
    await writeFile(path.join(source, 'frame.rs'), 'second save')
    await until(() => builds === 3)
    await writeFile(path.join(source, 'frame.rs'), 'save while building')
    await delay(550)
    assert.equal(builds, 3)
    hold.resolve()
    await until(() => prepared.length === 1)
    assert.deepEqual(prepared, ['4'])
    assert.equal(existsSync(initial.reload), false, 'a cold replacement cannot close the running client')
    // Editors often touch the same bytes again while the new exe starts.
    await writeFile(path.join(source, 'frame.rs'), 'save while building')
    await delay(100)
    warm.resolve()
    await until(() => builds === 4 && existsSync(initial.reload))
    await until(async () => {
      const cache = path.dirname(initial.directory)
      const snapshots = (await readdir(cache)).filter(name => name !== path.basename(initial.directory))
      if (snapshots.length !== 1) return false
      try { return await readFile(path.join(cache, snapshots[0], 'client'), 'utf8') === '4' }
      catch (error) { if (error.code !== 'ENOENT') throw error; return false }
    })
    assert.equal(maxBuilds, 1)
    assert.equal(windows.length, 1, 'a window can keep editing while a reload is requested')
    assert.equal(await readFile(path.join(initial.directory, 'client'), 'utf8'), '1')
    await writeFile(path.join(initial.directory, 'reload.view'), '{"page":"Agents"}')
    initial.closed.resolve()
    await until(() => windows.length === 2)
    const replacement = windows[1]
    assert.equal(await readFile(path.join(replacement.directory, 'client'), 'utf8'), '4')
    assert.equal(await readFile(path.join(replacement.directory, 'reload.view'), 'utf8'), '{"page":"Agents"}')
    assert.equal(existsSync(replacement.reload), false)
    await until(() => !existsSync(initial.directory))
    repeat = true
    await writeFile(path.join(source, 'frame.rs'), 'no binary change')
    await until(() => builds === 5 && activeBuilds === 0)
    await delay(150)
    assert.equal(existsSync(replacement.reload), false, 'an identical binary must not replace the running window')
    await writeFile(path.join(root, 'mobile/assets/icons/claude.png'), 'updated shared icon')
    await until(() => builds === 6 && activeBuilds === 0)
    repeat = false
    await writeFile(path.join(source, 'frame.rs'), 'fail preparation')
    await until(() => prepared.includes('7'))
    assert.deepEqual(prepared, ['4', '7'])
    assert.equal(existsSync(replacement.reload), false)
    await writeFile(path.join(source, 'frame.rs'), 'fixed preparation')
    await until(() => prepared.includes('8') && existsSync(replacement.reload))
    controller.abort()
    await running
    assert.equal(existsSync(path.join(replacement.directory, 'client')), true, 'Ctrl+C leaves the last window usable')
    replacement.closed.resolve()
  } finally {
    warm.resolve()
    hold.resolve()
    controller.abort()
    for (const window of windows) window.closed.resolve()
    await running?.catch(() => {})
    await rm(root, { recursive: true, force: true })
  }
})

test('the detached Windows watcher runs PowerShell with literal artifact paths', { skip: process.platform !== 'win32' }, async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "togle-watch's & files-"))
  try {
    const script = path.join(root, 'launch.ps1')
    const artifacts = path.join(root, 'built desktop')
    const library = path.join(artifacts, 'ghostty-vt.dll')
    const trace = path.join(root, 'trace.txt')
    await writeFile(script, [
      'param([string] $Artifacts, [string] $Ghostty)',
      '[IO.File]::WriteAllLines($env:TOGLE_TEST_WATCH_TRACE, @($Artifacts, $Ghostty))'
    ].join('\r\n'))
    const [command, ...args] = windowsWatchCommand(process.env.SystemRoot ?? 'C:\\Windows', script, artifacts, library)
    const child = spawn(command, args, {
      detached: true, windowsHide: true, stdio: ['ignore', 'ignore', 'pipe'],
      env: { ...process.env, TOGLE_TEST_WATCH_TRACE: trace }
    })
    let output = ''
    child.stderr.on('data', text => { output += text })
    const code = await new Promise((resolve, reject) => {
      child.once('error', reject)
      child.once('close', resolve)
    })
    assert.equal(code, 0, output)
    assert.deepEqual((await readFile(trace, 'utf8')).trimEnd().split(/\r?\n/), [artifacts, library])
  } finally {
    await rm(root, { recursive: true, force: true })
  }
})
