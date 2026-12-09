const RELAY_INVITATION = /^[A-Za-z0-9_-]{1,930}\.[A-Za-z0-9_-]{86}$/

export const isCloudflareInvite = (room: unknown): room is string =>
  typeof room === 'string' && RELAY_INVITATION.test(room)

export const cloudflareInviteCode = (room: string, secret: string): string | undefined =>
  isCloudflareInvite(room) && /^[0-9A-F]{64}$/.test(secret) ? `togle-pair:v2:${room}:${secret}` : undefined

export function readCloudflareInvite(value: string): { room: string; secret: string } | undefined {
  const [scheme, version, room, secret, extra] = value.trim().split(':')
  if (extra === undefined && scheme === 'togle-pair' && version === 'v2' && cloudflareInviteCode(room ?? '', secret ?? ''))
    return { room, secret }
}

export function readPhoneInvitation(value: string, cloudflareOnly: boolean): { room: string; secret: string } | undefined {
  if (cloudflareOnly) return readCloudflareInvite(value)
  const legacy = /^togle-pair:v1:([A-Za-z0-9_-]{22}):([0-9A-F]{64})$/.exec(value.trim())
  if (legacy) return { room: legacy[1], secret: legacy[2] }
}
