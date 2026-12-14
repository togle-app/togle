import type { RemoteRequest } from './reach'
import { CONNECTOR_TOOL_NAME } from './runner'
import { hideCommandSecrets, hideSecrets, MASKED_CREDENTIAL } from './secret-redaction'

export const REVIEW_ON_HOST = 'Review this command on its computer'

// Every line of a command is visible. Each folder and file must occupy a single line.
const hiddenCharacters = /[\x00-\x08\x0b-\x1f\x7f-\x9f\u00ad\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ud800-\udfff]/u
const readable = (value: unknown, max: number, command = false): value is string =>
  typeof value === 'string' && value.length <= max && !!value.trim() &&
  !hiddenCharacters.test(value) && (command || !/[\t\n]/.test(value)) &&
  !value.includes(MASKED_CREDENTIAL) && (command ? hideCommandSecrets(value) : hideSecrets(value)) === value

export function reviewableCommand(command?: string): command is string {
  return command !== REVIEW_ON_HOST && readable(command, 8_000, true)
}

export function reviewableConnector(name?: string): name is string {
  return readable(name, 256) && CONNECTOR_TOOL_NAME.test(name)
}

/** Apply the same rules before issuing a decision token and before offering it to a person.
 * A recognizable name without its arguments is only a preview. */
export function reviewDetails({ kind, folder, command, connector, files, danger }: Omit<RemoteRequest, 'id'>) {
  if (!readable(folder, 1_000)) return
  if (danger !== undefined && !readable(danger, 1_000)) return
  const warning = danger ? { danger } : {}
  if (kind === 'edit' && command === undefined && connector === undefined && Array.isArray(files) &&
      files.length && files.length <= 20 && files.every(file => readable(file, 400))) return { files, ...warning }
  if (kind !== 'command' || files !== undefined || !reviewableCommand(command)) return
  if (connector !== undefined) {
    if (!reviewableConnector(connector) || !command.startsWith(connector + '\n')) return
    try {
      const args = JSON.parse(command.slice(connector.length + 1))
      if (!args || typeof args !== 'object' || Array.isArray(args)) return
    } catch { return }
  }
  return { command, ...(connector ? { connector } : {}), ...warning }
}

/** Project only the fields the user reviewed. Keep the same bounds on the host and on every client. */
export function readApproval(request: RemoteRequest): RemoteRequest | undefined {
  const { id, kind, folder, approval } = request
  if (typeof id !== 'string' || !id.trim() || typeof approval !== 'string' || !/^[\w-]{43}$/.test(approval)) return
  const details = reviewDetails(request)
  if (details) return { id, kind, folder, approval, ...details }
}

export function canReviewApproval(request: RemoteRequest): boolean {
  return !!readApproval(request)
}

export type ApprovalChoice = 'allow-once' | 'refuse-approval'

export function approvalConfirmation(choice: ApprovalChoice, host: string): string {
  return `${choice === 'allow-once' ? 'Approval' : 'Refusal'} sent to ${host}.`
}

export function approvalTitle(request: RemoteRequest): string {
  return request.connector ? connectorTitle(request.connector) : request.kind === 'edit' ? 'Allow file changes?' : 'Allow this action?'
}

export function connectorTitle(tool: string): string {
  const parts = CONNECTOR_TOOL_NAME.exec(tool)
  if (!parts) return tool
  const server = parts[1].replace(/^claude_ai_/, '').replace(/[_-]+/g, ' ').trim()
  const action = parts[2].replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').trim()
  if (!server || !action) return tool
  return `${server} · ${action.charAt(0).toUpperCase()}${action.slice(1)}`
}
