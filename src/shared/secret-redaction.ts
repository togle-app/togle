const HIDDEN = '••••'
export { HIDDEN as MASKED_CREDENTIAL }

const FORMATTED_CREDENTIALS = [
  /-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|$)/g,
  /\b(?:sk|pk|rk)[-_][A-Za-z0-9_-]{16,}/g,
  /\b(?:gh[pousr]|github_pat|glpat|hf|npm|pypi)[-_][A-Za-z0-9_-]{16,}/g,
  /\bxox[aboprs][-_][A-Za-z0-9_-]{10,}/g,
  /\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/g,
  /\bAIza[0-9A-Za-z_-]{16,}/g,
  /\bwhsec_[A-Za-z0-9+/=]{20,}/g,
  /\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}/g,
  /\bGOCSPX-[A-Za-z0-9_-]{20,}/g,
  /\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g
]

const LABELED_CREDENTIALS = [
  /\b(https:\/\/hooks\.slack\.com\/services\/)[A-Za-z0-9/_-]{20,}/g,
  /\b(https:\/\/(?:discord|discordapp)\.com\/api\/webhooks\/\d+\/)[A-Za-z0-9_-]{20,}/g,
  /\b((?:Account|SharedAccess)Key=)[^;\s"']{10,200}/g,
  /(\bcurl\b[^\n]{0,200}?\s(?:-u|--user)\s+[^:\s]{1,100}:)\S{1,200}/g,
  /(\bmysql(?:dump|admin)?\b[^\n]{0,200}?\s-p)[^\s-]\S{0,200}/g,
  /(\bdocker\s+login\b[^\n]{0,200}?\s(?:-p|--password)[\s=]+)\S{1,200}/g
]
const AUTH_CREDENTIAL = /\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{16,}/gi
const URL_PASSWORD = /(\b[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s/:@]*:)[^\s/@]+@/g

/** Recognize credentials from their format or the syntax that carries them. */
export function redactCredentialFormats(text: string, mask: string, { keepAuthScheme = false } = {}): string {
  for (const format of FORMATTED_CREDENTIALS) text = text.replace(format, mask)
  for (const format of LABELED_CREDENTIALS) text = text.replace(format, (_match, label: string) => label + mask)
  return text.replace(AUTH_CREDENTIAL, (_match, scheme: string) => keepAuthScheme ? scheme + ' ' + mask : mask)
    .replace(URL_PASSWORD, (_match, address: string) => address + mask + '@')
}

const CREDENTIAL_NAME = 'password|passwd|pwd|secret|token|(?:api|access|private|signing)[-_]?key|client[-_]?secret|service[-_]?role[-_]?key'
const QUOTED_VALUE = String.raw`"(?:[^"\\\x60]|[\\\x60][\s\S])*"|'(?:[^'\\]|\\[\s\S])*'`
// Shell assignments can join quoted and unquoted parts without a space.
const ASSIGNED_VALUE = String.raw`(?:${QUOTED_VALUE}|\\[^\r\n]|[^\s"',;\\\x60])+|["'][^\r\n]*`
const ASSIGNMENT = new RegExp(String.raw`(\b(?:[a-z0-9_]+_)?(?:${CREDENTIAL_NAME}|pass)[ \t]*=[ \t]*)(${ASSIGNED_VALUE})`, 'gi')
const VALUE = String.raw`${QUOTED_VALUE}|[^\s"',;]{4,}`
const EXPLICIT_VALUE = new RegExp(String.raw`(\b(?:${CREDENTIAL_NAME}|pass)[ \t]*:[ \t]*|--(?:[a-z0-9]+[-_])*(?:${CREDENTIAL_NAME}|pass)[ \t]+)(${VALUE})`, 'gi')
const AFTER_CREDENTIAL = String.raw`(\b(?:${CREDENTIAL_NAME})[ \t]+)`
// In prose, a credential name followed by a space needs evidence of a value, such as quotes or a generated identifier.
const OPAQUE_VALUE = String.raw`(?=[A-Za-z0-9._~+/=-]*[0-9])[A-Za-z0-9._~+/=-]{16,}(?![A-Za-z0-9._~+/=-])`
const IMPLICIT_VALUE = new RegExp(String.raw`${AFTER_CREDENTIAL}(${QUOTED_VALUE}|${OPAQUE_VALUE})`, 'gi')
const COMMAND_VALUE = new RegExp(String.raw`${AFTER_CREDENTIAL}(${VALUE})`, 'gi')
const JSON_CREDENTIAL = new RegExp(String.raw`("(?:[a-z0-9_-]+[_-])?(?:${CREDENTIAL_NAME}|(?:access|auth|refresh|id)[-_]?token|pass|authorization|cookie)"\s*:\s*)("(?:[^"\\]|\\.)*")`, 'gi')

const hideValue = (match: string, label: string, value: string): string =>
  value === '""' || value === "''" ? match : label + HIDDEN

/** Hide recognized credentials in text shared with other devices. */
export function hideSecrets(text: string): string {
  return redactCredentialFormats(text, HIDDEN)
    .replace(ASSIGNMENT, hideValue).replace(EXPLICIT_VALUE, hideValue).replace(JSON_CREDENTIAL, hideValue)
    .replace(IMPLICIT_VALUE, hideValue)
}

/** Commands may pass a credential as a positional argument. */
export function hideCommandSecrets(command: string): string {
  return hideSecrets(command).replace(COMMAND_VALUE, hideValue)
}
