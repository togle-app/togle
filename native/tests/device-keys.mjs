// The Native host keeps one device key for each data folder in the Windows
// Credential Manager. Windows stops saving any new entry at about 630, so a
// disposable folder takes its keys along.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readdir } from 'node:fs/promises'

/** The name that `native/host/src/vault.rs` gives the key of one folder. */
export const deviceKey = folder =>
  createHash('sha256').update('\\\\?\\' + folder).digest('hex') + '.app.togle.native.dev.reach'

/** Call this before the folder itself is removed. `root` is its real path. */
export async function removeDeviceKeys(root) {
  if (process.platform !== 'win32') return
  const folders = new Set([root])
  for (const entry of await readdir(root, { recursive: true, withFileTypes: true })) {
    if (entry.isFile() && entry.name.endsWith('.sealed')) folders.add(entry.parentPath)
  }
  for (const folder of folders) {
    // Not every folder has a key. The command fails then.
    try {
      execFileSync('cmdkey', ['/delete:' + deviceKey(folder)], { windowsHide: true, stdio: 'ignore' })
    } catch {}
  }
}
