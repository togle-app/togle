// The renderer test fixture expects Electron's isolated preload bridge.
// All bindings stay inside this temporary window. No native IPC is available.
export const contextBridge = { exposeInMainWorld(name, value) { window[name] = value } }
export const webUtils = {getPathForFile:()=>''}
export const ipcRenderer = {on(){},async invoke(){}}
export const readJson = async()=>null
export const writeJson = async()=>{}
// Only the fixture's synthetic conversation cursors use this token.
const tokens = new Map()
export const createHash = () => ({
  update(data) {
    if (!tokens.has(data)) tokens.set(data,'mock-'+tokens.size)
    return {digest:()=>tokens.get(data)}
  }
})
