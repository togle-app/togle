export type ReleaseChannel = 'dev' | 'beta' | 'stable'
declare const __TOGLE_RELEASE_CHANNEL__: ReleaseChannel
declare const __TOGLE_CUSTOM_RELAY__: string | undefined

// A channel is part of the binary. Environment variables must never switch an installed app's profile or update feed.
export const releaseChannel: ReleaseChannel = typeof __TOGLE_RELEASE_CHANNEL__ === 'undefined' ? 'stable' : __TOGLE_RELEASE_CHANNEL__
export const betaBuild = releaseChannel === 'beta'
export const devBuild = releaseChannel === 'dev'
export const productName = devBuild ? 'Togle Dev' : betaBuild ? 'Togle Beta' : 'Togle'
export const commandName = devBuild ? 'togle-dev' : betaBuild ? 'togle-beta' : 'togle'
export const profileName = releaseChannel === 'stable' ? 'Togle' : commandName
export const customRelay = typeof __TOGLE_CUSTOM_RELAY__ !== 'undefined' ? __TOGLE_CUSTOM_RELAY__ : undefined
