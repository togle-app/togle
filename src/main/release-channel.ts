import { desktopProduct, releaseChannel } from '../shared/product'
export { releaseChannel, type ReleaseChannel } from '../shared/product'

declare const __TOGLE_CUSTOM_RELAY__: string | undefined

export const betaBuild = releaseChannel === 'beta'
export const devBuild = releaseChannel === 'dev'
export const productName = desktopProduct.name
export const commandName = desktopProduct.command
export const profileName = releaseChannel === 'stable' ? 'Togle' : commandName
export const customRelay = typeof __TOGLE_CUSTOM_RELAY__ !== 'undefined' ? __TOGLE_CUSTOM_RELAY__ : undefined
