import type { ReachState } from '@shared/reach'

/** The only deep link the beta accepts. No account information, file paths, or actions are carried in it. */
export function codeFromDeviceLink(arguments_: readonly string[]): string | undefined {
  const codes = new Set<string>()
  for (const value of arguments_) {
    const match = /^togle:\/\/connect\/?\?code=([0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4})$/i.exec(value)
    if (match?.[0] === value) codes.add(match[1].toUpperCase())
  }
  return codes.size === 1 ? codes.values().next().value : undefined
}

/** A browser link starts a pairing exchange only on a signed-in, connected managing PC. */
export function deviceLinkStep(state: ReachState): 'wait' | 'account' | 'devices' | 'busy' | 'ready' {
  if (state.cloudflareOnly) return 'devices'
  if (state.accountPaused) return 'account'
  if (!state.me) return 'wait'
  if (!state.account) return 'account'
  if (state.adding && state.adding.stage !== 'added' && state.adding.stage !== 'failed') return 'busy'
  if (state.canManageDevices && state.standing === 'member' && state.link === 'member' && state.connection === 'on') return 'ready'
  return 'devices'
}
