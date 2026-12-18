export type ReleaseChannel = 'dev' | 'beta' | 'stable'
declare const __TOGLE_RELEASE_CHANNEL__: ReleaseChannel

// Desktop and Linux embed their channel at build time. Mobile passes its generated channel explicitly.
export const releaseChannel: ReleaseChannel = typeof __TOGLE_RELEASE_CHANNEL__ === 'undefined' ? 'stable' : __TOGLE_RELEASE_CHANNEL__

export const DEV_GUIDE = 'https://github.com/togle-app/togle/blob/build/docs/development.md'
const releases = 'https://github.com/togle-app/togle/releases'

const dev = {
  name: 'Togle Dev', command: 'togle-dev',
  deviceUpdate: 'Run the same Togle Dev build on both devices to reconnect.',
  serverUpdate: 'Sync Togle Dev to this server from your build checkout to reconnect.',
  serverLink: DEV_GUIDE + '#daily-controls', serverLabel: 'Dev sync guide'
}
const beta = {
  name: 'Togle Beta', command: 'togle-beta',
  deviceUpdate: 'Update Togle Beta on this device to reconnect.',
  serverUpdate: 'Install the latest Togle Beta on this server to reconnect.',
  serverLink: releases, serverLabel: 'Linux beta releases'
}
const stable = {
  name: 'Togle', command: 'togle',
  deviceUpdate: 'Update Togle on this device to reconnect.',
  serverUpdate: 'Install the latest Togle on this server to reconnect.',
  serverLink: releases + '/latest', serverLabel: 'Latest Linux release'
}

export function productFor(channel: string) {
  if (channel === 'dev') return dev
  if (channel === 'beta') return beta
  return stable // Mobile calls the stable channel production.
}

export const desktopProduct = productFor(releaseChannel)
