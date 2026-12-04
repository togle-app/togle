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
    if (!isConnected) {
      previous = null
      return
    }
    // Keep known route details when a connected update temporarily omits them.
    const networkType = type === 'unknown' ? previous?.type : type
    const typeChanged = previous?.type !== undefined && networkType !== previous.type
    const lastAddress = typeChanged ? undefined : previous?.address
    const address = details?.ipAddress || lastAddress
    const addressChanged = lastAddress !== undefined && address !== lastAddress
    const changed = previous === null || typeChanged || addressChanged
    previous = { type: networkType, address }
    if (changed) wake('network')
  })
  return () => {
    app.remove()
    unwatch()
  }
}
