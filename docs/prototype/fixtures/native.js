// React Native Web has no hardware back button. Escape performs the same action.
export * from 'react-native-web'
const backHandlers = new Set()
export const BackHandler={
  addEventListener(name,handle) {
    backHandlers.add(handle)
    return {remove:()=>backHandlers.delete(handle)}
  }
}
window.addEventListener('keydown',event=>{
  if (event.key==='Escape' && !event.defaultPrevented) {
    for (const handle of [...backHandlers].reverse()) if (handle()) {event.preventDefault();break}
  }
})
