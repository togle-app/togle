import { execFile } from 'node:child_process'
import path from 'node:path'
import { promisify } from 'node:util'

const execute = promisify(execFile)

// LDPlayer has no Android Studio emulator console. Bind its configured serial to
// exactly one named, running instance, then pin the current Android user as well.
export function devInstance(list, serial) {
  const matches = list.trim().split(/\r?\n/).map(line => line.split(','))
    .filter(row => row[1] === 'Togle Dev')
  if (matches.length !== 1 || !/^\d+$/.test(matches[0][0]) ||
      serial !== 'emulator-' + (5554 + 2 * Number(matches[0][0]))) {
    throw Error('Check the Togle Dev instance and its ADB serial in LDPlayer.')
  }
  return matches[0]
}

export async function pinEmulator({ device, serial, get, signal, listInstances }) {
  const home = get('TOGLE_LDPLAYER_HOME')
  if (home && serial === get('ANDROID_SERIAL')) {
    const list = listInstances ?? (async () => (await execute(path.join(home, 'ldconsole.exe'), ['list2'],
      { windowsHide: true, timeout: 8000, signal })).stdout)
    async function identity() {
      const [index, , , , running, pid] = devInstance(await list(), serial)
      if (running !== '1' || !/^[1-9]\d*$/.test(pid)) throw Error('Open the configured Togle Dev instance in LDPlayer.')
      const user = await device('shell', 'am', 'get-current-user')
      const boot = await device('shell', 'cat', '/proc/sys/kernel/random/boot_id')
      if (!/^\d+$/.test(user) || !/^[\da-f-]{36}$/i.test(boot)) throw Error('Could not identify the LDPlayer Android user and boot.')
      return { instance: [index, pid, boot].join('/'), user }
    }
    const pinned = await identity()
    return {
      name: 'LDPlayer Togle Dev (user ' + pinned.user + ')',
      user: pinned.user,
      async confirm() {
        const now = await identity()
        if (now.user !== pinned.user) {
          throw Object.assign(Error('The LDPlayer Android user changed. Return to the original Dev user.'), { code: 75 })
        }
        if (now.instance !== pinned.instance) {
          throw Object.assign(Error('The LDPlayer instance changed. Verify the Dev user and restart watch mode.'), { code: 'LD_RESTART' })
        }
      }
    }
  }
  async function avdName() {
    const name = (await device('emu', 'avd', 'name')).split(/\r?\n/, 1)[0].trim()
    if (!name || /^OK$|^KO:/i.test(name)) throw Error('Android could not identify the selected emulator.')
    return name
  }
  const name = await avdName()
  return {
    name,
    async confirm() {
      if (await avdName() !== name) throw Error('The selected Android serial belongs to a different emulator.')
    }
  }
}

export function stackOptions(args, env, tools) {
  let target, serial, watch = false, lan = false
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]
    if (arg === '--watch' && !watch) watch = true
    else if (arg === '--lan' && !lan) lan = true
    else if (arg === '--serial' && !serial && /^emulator-\d+$/.test(args[i + 1] ?? '')) serial = args[++i]
    else if (!arg.startsWith('-') && !target) target = arg
    else throw Error('Use dev:all [VPS] [--watch] [--serial emulator-<port>] [--lan].')
  }
  if (serial && !watch) throw Error('Use --serial with --watch, or set ANDROID_SERIAL for a regular connection.')
  if (watch && !serial) {
    const configured = (env.ANDROID_SERIAL || tools.ANDROID_SERIAL)?.trim()
    if (/^emulator-\d+$/.test(configured ?? '')) serial = configured
  }
  return { target, watch, serial, lan }
}
