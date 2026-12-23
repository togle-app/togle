import { execFile, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { existsSync } from 'node:fs'
import path from 'node:path'
import { promisify } from 'node:util'
import type { PendingRequest } from '@shared/runner'
import { JsonRpcPeer, list, rec, text } from './jsonrpc'

// Only the TUI gets a callback address. Keep it out of the command line,
// Codex's hook list and the user's config. Never run a project-local curl.
const matcher = '^(Bash|apply_patch)$'
const timeout = 3600
const run = promisify(execFile)
async function permissionCommand() {
  const win = process.platform === 'win32'
  const curl = win ? path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'curl.exe').replaceAll('\\', '/') : '/usr/bin/curl'
  if (!/^(?:[a-z]:)?[a-z0-9_./-]+$/i.test(curl) || !existsSync(curl)) return
  // Windows hooks can run under different shells. Let curl read the variable
  // itself there. --variable and --expand-url were added in curl 8.3.
  if (win) {
    const { stdout } = await run(curl, ['--disable', '--version'], { windowsHide: true, timeout: 2000 })
    const version = /^curl (\d+)\.(\d+)/.exec(stdout)
    if (!version || +version[1] < 8 || (+version[1] === 8 && +version[2] < 3)) return
  }
  const address = win ? '--variable "%TOGLE_CODEX_CALLBACK" --expand-url "{{TOGLE_CODEX_CALLBACK}}"' : '--url "$TOGLE_CODEX_CALLBACK"'
  return curl + ' --disable --silent --fail --noproxy "*" --proto "=http" --connect-timeout 1 --max-time ' +
    (timeout - 5) + ' --header "Content-Type: application/json" --data-binary "@-" ' + address
}

// Ask this CLI about the exact, fixed handler Togle supplied. Never grant
// trust to an existing project, user or plugin hook, or override a disabled
// or modified one. Both flags live for one invocation only.
export function permissionFlags(command: string, data: unknown) {
  const result = rec(list(rec(data).data)[0])
  if (list(result.errors).length) return
  const entries = list(result.hooks).map(rec).filter(h => h.source === 'sessionFlags' && h.eventName === 'permissionRequest')
  if (entries.length !== 1) return
  const h = entries[0]
  const key = text(h.key), hash = text(h.currentHash)
  if (h.enabled !== true || h.isManaged !== false || h.async !== false || h.handlerType !== 'command' ||
      h.matcher !== matcher || h.command !== command || h.timeoutSec !== timeout ||
      !/^(?:[a-z]:)?[\\/]?<session-flags>[\\/]config\.toml:permission_request:0:0$/i.test(key) ||
      !/^sha256:[a-f0-9]{64}$/.test(hash) || (h.trustStatus !== 'untrusted' && h.trustStatus !== 'trusted')) return
  return [...handlerFlags(command), '-c', 'hooks.state={' + JSON.stringify(key) + '={trusted_hash="' + hash + '"}}']
}

function handlerFlags(command: string) {
  return ['-c', 'hooks.PermissionRequest=[{matcher="' + matcher + '",hooks=[{type="command",command=' +
    JSON.stringify(command) + ',timeout=' + timeout + '}]}]']
}

// A short-lived capability query. It never starts, subscribes to or resumes
// a thread. Older CLIs and restricted profiles keep the native prompt.
export async function directPermissionFlags(program: string[], env: NodeJS.ProcessEnv, folder: string) {
  const command = await permissionCommand()
  if (!command) return
  const child = spawn(program[0], [...program.slice(1), 'app-server', '--listen', 'stdio://', ...handlerFlags(command)],
    { cwd: folder, env, windowsHide: true, stdio: 'pipe' })
  const peer = new JsonRpcPeer(child, {
    async request() { throw new Error('No session is open.') }, notification() {}, closed() {}
  }, false)
  try {
    await peer.request('initialize', { clientInfo: { name: 'togle', version: '1' }, capabilities: { experimentalApi: true } }, 4000)
    peer.notify('initialized')
    return permissionFlags(command, await peer.request('hooks/list', { cwds: [folder] }, 4000))
  } finally { peer.close() }
}

// Only concrete, one-shot commands or complete patches from this writer.
// Native Codex handles network controls, sign-in, connectors and questions.
export function directPermission(event: Record<string, unknown>, thread: string, folder: string): PendingRequest | undefined {
  if (event.hook_event_name !== 'PermissionRequest' || event.session_id !== thread || event.agent_id ||
      !text(event.turn_id) || (event.tool_name !== 'Bash' && event.tool_name !== 'apply_patch')) return
  const input = rec(event.tool_input)
  const raw = text(input.command)
  if (!raw.trim() || Object.keys(input).some(key => !['command', 'description', 'sandbox_permissions'].includes(key))) return
  // Use the command view for patches as well so the reviewer sees their
  // complete content, including on paired devices, never a list of paths alone.
  const command = event.tool_name === 'apply_patch' ? 'apply_patch\n' + raw : raw
  return { id: randomUUID(), kind: 'command', command, raw: command, folder: text(event.cwd) || folder,
    reason: text(input.description) || undefined, offersAlways: false, terminalApproval: true }
}
