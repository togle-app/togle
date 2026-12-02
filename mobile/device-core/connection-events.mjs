import NetInfo from '@react-native-community/netinfo'
import { AppState } from 'react-native'

/** Foreground transitions and changes to a usable network. */
export function watchConnection(wake) {
  let appState = AppState.currentState
  const app = AppState.addEventListener('change', state => {
    const resumed = state === 'active' && appState !== 'active'
    appState = state
    if (resumed) wake('foreground')
  })
  let previous
  const unwatch = NetInfo.addEventListener(({ type, isConnected, details }) => {
    if (isConnected === null) return
    const network = isConnected ? `${type}:${details?.ipAddress ?? ''}` : 'offline'
    const changed = previous !== undefined && previous !== network
    previous = network
    if (changed && isConnected) wake('network')
  })
  return () => {
    app.remove()
    unwatch()
  }
}
