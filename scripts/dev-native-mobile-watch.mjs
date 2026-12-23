import { watchNativeSources } from './dev-native-sources.mjs'

const sources = [
  ['native', false, /^(?:Cargo\.toml|Cargo\.lock|dev-services\.ps1)$/],
  ['native/.cargo', false, /^config(?:\.toml)?$/],
  ['native/android-replay', true, /\.(?:rs|toml|lock|gradle|properties|xml|java|kt|ps1|sh|py)$/],
  ...['ghostty', 'reach', 'session'].map(crate => ['native/' + crate, true, /\.(?:rs|toml|h)$/]),
  // Only the terminal library is compiled into a phone, never the desktop binary.
  ['native/terminal', true, /^(?:Cargo\.toml|src[/\\](?:agent_setup|canvas|keyboard|theme|ui|lib)(?:\.rs|[/\\].*\.rs))$/],
  ['mobile/assets/icons', false, /\.png$/i],
  ['mobile/android/app/src/main/assets/fonts', false, /\.(?:ttf|otf|txt)$/i],
  ['mobile/assets', false, /^togle\.png$/i]
]

export function watchNativePhone(root, signal, rebuild, options) {
  return watchNativeSources(root, sources, signal, rebuild, options)
}
