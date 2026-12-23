import { createHash } from 'node:crypto'
import { copyFileSync, createReadStream, writeFileSync } from 'node:fs'
import { copyFile, mkdir, mkdtemp, rm, rmdir, stat } from 'node:fs/promises'
import path from 'node:path'
import { watchNativeSources } from './dev-native-sources.mjs'

const crates = ['ghostty', 'host', 'reach', 'session', 'terminal']

// Windows can emit a change event for an unchanged file. Avoid replacing a live
// app or copying hundreds of MB on a no-op build. Cache by file identity, not name.
function artifactFingerprint(files) {
  const cache = new Map()
  return async signal => {
    const revisions = []
    for (const file of Object.values(files)) {
      const { dev, ino, size, mtimeNs, ctimeNs } = await stat(file, { bigint: true })
      const key = [dev, ino, size, mtimeNs, ctimeNs].join('/')
      let entry = cache.get(file)
      if (entry?.key !== key) {
        const hash = createHash('sha256')
        for await (const bytes of createReadStream(file, { signal, highWaterMark: 1024 * 1024 })) hash.update(bytes)
        entry = { key, digest: hash.digest('hex') }
        cache.set(file, entry)
      }
      revisions.push(entry.digest)
    }
    return revisions.join('/')
  }
}


export function windowsWatchCommand(systemRoot, script, artifacts, ghostty, prepare = false) {
  const powershell = path.join(systemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe')
  const cmd = path.join(systemRoot, 'System32/cmd.exe')
  const quote = value => "'" + value.replaceAll("'", "''") + "'"
  const invocation = '& ' + quote(script) + ' -Artifacts ' + quote(artifacts) + ' -Ghostty ' + quote(ghostty)
    + (prepare ? ' -PrepareReload' : '')
  const action = 'try { ' + invocation + ' } catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }'
  const encoded = Buffer.from(action, 'utf16le').toString('base64')
  // Directly detached Windows PowerShell can exit without evaluating its command.
  // Keep the launcher detached through cmd.exe and keep user paths out of its parser.
  return [cmd, '/d', '/c', powershell, '-NoLogo', '-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden',
    '-EncodedCommand', encoded]
}

const sources = [
  ['native', false, /^(?:Cargo\.toml|Cargo\.lock)$/],
  ['native/.cargo', false, /^config(?:\.toml)?$/],
  ...crates.flatMap(crate => [
    ['native/' + crate, false, /^(?:Cargo\.toml|build\.rs)$/],
    ['native/' + crate + '/src', true, /^(?!bin[/\\]).*\.(?:rs|md|json|toml|ya?ml|h|wgsl)$/]
  ]),
  ['native/android-replay/vendor/eframe', false, /^Cargo\.toml$/],
  ['native/android-replay/vendor/eframe/src', true, /\.rs$/],
  ['build', false, /^icon\.ico$/],
  ['mobile/assets/icons', false, /\.png$/i],
  ['mobile/android/app/src/main/assets/fonts', false, /\.(?:ttf|otf|txt)$/],
  ['src/main', false, /^release-key\.ts$/],
  ['src/main/runners', false, /^agent-packages\.json$/],
  ['src/main/geni/skills', true, /\.(?:md|json|ya?ml)$/]
]

export async function watchNativeDesktop({ root, target, signal, files, build, prepare, launch }) {
  const local = new AbortController()
  const watching = AbortSignal.any([signal, local.signal])
  const finished = Promise.withResolvers()
  const names = Object.keys(files)
  await mkdir(target, { recursive: true })
  const workspace = await mkdtemp(path.join(target, 'dev-watch-'))
  const fingerprint = artifactFingerprint(files)
  let current, pending, closing, staged

  // Remove only files created by this watcher in its own per-build directory.
  async function discard(directory, keepWindow = false) {
    if (!directory) return
    try {
      await rm(path.join(directory, 'reload'), { force: true })
      if (keepWindow) return
      await rm(path.join(directory, 'reload.owner'), { force: true })
      await rm(path.join(directory, 'reload.view'), { force: true })
      await Promise.all(names.map(name => rm(path.join(directory, name), { force: true })))
      await rmdir(directory)
    } catch (error) {
      if (error.code !== 'ENOENT') console.warn('Native Dev could not remove its watcher cache. ' + error.message)
    }
  }

  function open(directory) {
    const request = path.join(directory, 'reload')
    current = directory
    void launch(directory, request).then(async () => {
      if (watching.aborted) return
      current = undefined
      const next = pending
      pending = undefined
      if (next) {
        try { copyFileSync(path.join(directory, 'reload.view'), path.join(next, 'reload.view')) }
        catch (error) {
          if (error.code !== 'ENOENT') console.warn('Could not restore the Dev view. ' + error.message)
        }
      }
      closing = discard(directory)
      if (next) open(next)
      else local.abort()
      await closing
      if (!next) finished.resolve()
    }).catch(async error => {
      if (!watching.aborted) {
        current = undefined
        closing = discard(directory)
        finished.reject(error)
        await closing
      }
    })
  }

  async function rebuild(signal, superseded, changedAfterBuild) {
    await build(signal)
    if (superseded()) return
    const revision = await fingerprint(watching)
    if (revision === staged || await changedAfterBuild()) return
    const directory = await mkdtemp(path.join(workspace, 'build-'))
    try {
      for (const name of names) await copyFile(files[name], path.join(directory, name))
      if (await changedAfterBuild()) return
      // Hash, stage and test the Windows binaries while the user can still
      // work. A failed warm-up must leave the running client and host alone.
      if (current && prepare) {
        await prepare(directory, path.join(directory, 'reload'))
        if (await changedAfterBuild()) return
      }
      if (!current) open(directory)
      else {
        writeFileSync(path.join(current, 'reload'), '')
        const previous = pending
        pending = directory
        await discard(previous)
        console.log('Native Dev rebuilt. The window will reopen when it can close safely.')
      }
      staged = revision
    } finally {
      if (directory !== current && directory !== pending) await discard(directory)
    }
  }

  const changes = watchNativeSources(root, sources, watching, rebuild, {
    onError: message => console.error('Native Dev rebuild failed. ' + message)
  })
  try {
    await Promise.race([changes, finished.promise])
  } finally {
    local.abort()
    await Promise.allSettled([changes, closing])
    await discard(pending)
    await discard(current, true)
    if (!current) {
      try { await rmdir(workspace) }
      catch (error) {
        if (!['ENOENT', 'ENOTEMPTY'].includes(error.code)) {
          console.warn('Native Dev could not remove its watcher cache. ' + error.message)
        }
      }
    }
  }
}
