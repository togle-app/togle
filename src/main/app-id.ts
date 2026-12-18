import { app } from 'electron'
import { mkdirSync } from 'node:fs'
import path from 'node:path'
import { betaBuild, devBuild, productName, profileName } from './release-channel'

/**
 * The id Windows knows Togle by (the application user model id). It groups Togle's windows on the taskbar, and a notification and the
 * Start menu take Togle's name and icon from the Start menu shortcut that carries it. So an id can belong to one app only: if a second
 * shortcut carries it, Windows may pick that one and show its name and icon instead.
 *
 * The installed app has the builder's `appId`, and its shortcut carries it. Togle run from the source, a test or a preview is Electron's
 * own exe: with the installed app's id it took the id for itself (a Start menu entry "Electron" held it, and the installed Togle showed
 * Electron's name and icon), so it has an id of its own.
 */
export const APP_ID = devBuild ? 'io.togle.app.dev' : betaBuild ? 'io.togle.app.beta' : 'io.togle.app'

// The live Electron entry is compiled under dist-dev/live so release builds can use out/ independently.
export function sourceRoot(): string {
  const base = app.getAppPath()
  return devBuild && path.basename(base) === 'live' && path.basename(path.dirname(base)) === 'dist-dev'
    ? path.resolve(base, '../..') : base
}

export const appUserModelId = (packaged: boolean): string => (packaged ? APP_ID : `${APP_ID}.source`)

export const TOAST_ACTIVATOR = devBuild ? '{381F6AD1-ED9D-4BFA-BF88-4CBEE3FD538C}' : betaBuild ? '{F35B2FFB-B9CC-42BE-A01A-85FDEE820394}' : '{38D38FEF-DC19-4C9F-A11D-30B1AC603BD9}'

if (devBuild || (betaBuild && app?.isPackaged)) {
  const folder = path.join(app.getPath('appData'), profileName)
  mkdirSync(folder, { recursive: true, mode: 0o700 })
  app.setName(productName)
  app.setPath('userData', folder)
  if (devBuild) {
    app.setPath('sessionData', folder)
    // A login, logout or account switch in a Dev runner must not change the user's daily CLI login.
    for (const [name, provider] of [['CODEX_HOME', 'codex'], ['CLAUDE_CONFIG_DIR', 'claude'], ['HERMES_HOME', 'hermes']]) {
      const home = path.join(folder, 'defaults', provider)
      mkdirSync(home, { recursive: true, mode: 0o700 })
      process.env[name] = home
    }
    for (const key of ['OPENAI_API_KEY', 'CODEX_API_KEY', 'ANTHROPIC_API_KEY', 'ANTHROPIC_AUTH_TOKEN', 'CLAUDE_CODE_OAUTH_TOKEN']) {
      delete process.env[key]
    }
  }
}
