// Build the app components against local fixtures. A classic script per device
// works inside srcdoc when index.html is opened directly from disk.
import { build, normalizePath } from 'vite'
import { navigation } from './navigation.mjs'
import react from '@vitejs/plugin-react'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

// The preview bundles production React below, even when launched from Dev.
process.env.NODE_ENV = 'production'
const here = dirname(fileURLToPath(import.meta.url))
const root = resolve(here, '../..')
const local = path => resolve(here, path)
const source = path => resolve(root, path)
const api = readFileSync(source('src/shared/api.ts'), 'utf8')
const names = Array.from(api.matchAll(/^  (\w+)\(/gm), m => m[1])
const device = process.argv[2]
for (const name of device ? [device] : ['desktop', 'phone']) {
  if (!['desktop','phone'].includes(name)) throw new Error('Unknown device')
  await build({
    root,
    configFile: false,
    publicDir: false,
    define: {
      __API_NAMES__: JSON.stringify(names),
      __DEV__: 'false', global: 'globalThis',
      'process.platform': '"win32"',
      'process.env.NODE_ENV': '"production"',
      'process.env': '{}'
    },
    plugins: [{
      name:'prototype-bindings',
      enforce:'pre',
      resolveId(id, from='') {
        // Render Togle's task lists on both devices. Only the data and IPC are simulated.
        if ((from.endsWith('/renderer/src/Todo.tsx') && id === './ScheduledJobs') ||
            (from.endsWith('/mobile/src/Todo.tsx') && id === './TaskViews')) return normalizePath(local('TodoViews.jsx'))
        // Exercise the real meeting planner with in-memory storage and a fake
        // CalendarService. Do not pull credentials, CLI processes or IPC into the preview.
        if ((from.endsWith('/main/geni/planner.ts') || from.endsWith('/main/geni/meeting-sources.ts') ||
             from.endsWith('/main/geni/agent-reply.ts')) && ['./workspace','./store','./learning'].includes(id))
          return normalizePath(local('fixtures/planner-adapters.js'))
        // Use the same module ID as the desktop fixture on Windows so that
        // pausing the app's capture controls also pauses the sample caption.
        if (from.endsWith('/renderer/src/useCall.ts') && ['./audio/capture','./audio/meeting-recording'].includes(id))
          return normalizePath(local('fixtures/meeting-call.js'))
        if (from.endsWith('/main/settings.ts') && id === './storage') return local('fixtures/bridge.js')
        if (from.includes('/renderer/src/') && id === './TerminalView') return local('Terminal.jsx')
        if (from.endsWith('/renderer/src/Shell.tsx') && id === './geni/Geni') return local('desktop-geni.jsx')
        if (from.includes('/mobile/src/')) {
          if (['../account','./account','./config.generated','./device-client','./terminal','./PairingScanner'].includes(id)) return local('fixtures/mobile.jsx')
          if (id === './LiveTerminal') return local('PhoneTerminal.jsx')
          if (id === './geni/GeniTab') return local('phone-geni.jsx')
        }
      },
      transform(code, id) {
        const bound=navigation(code,id)
        if (bound!==code && name==='desktop') return bound
        code=bound
        // Electron normally changes the system media query for this window.
        // Use the same renderer tokens when reviewing Appearance in a browser.
        if (name==='desktop' && id.endsWith('/renderer/src/design.css')) {
          const [dark,light] = Array.from(code.matchAll(/:root\s*(\{[^}]*\})/g),match=>match[1])
          return code+'\n:root[data-appearance=dark]'+dark+'\n:root[data-appearance=light]'+light
        }
        if (id.includes('/mobile/src/') && id.endsWith('.tsx')) {
          return code.replace(/useNativeDriver:\s*true/g,'useNativeDriver:false').replace(/require\(['"]([^'"]+\.png)['"]\)/g, (_,file)=>JSON.stringify('data:image/png;base64,'+readFileSync(resolve(dirname(id), file),'base64')))
        }
        if (id.endsWith('/renderer/src/TaskBox.tsx')) return code
          .replaceAll('localStorage.', 'previewStorage.')
          .replace("const STORE =", "const previewStorage={getItem:()=>null,setItem:()=>{}}\nconst STORE =")
        if (id.endsWith('/renderer/src/useCall.ts')) return code.replace('warmUpAudio().catch(() => undefined)', 'void 0')
        // Preserve Togle's real provider picker and validation controls. The
        // mock key stays read-only so review never needs a real credential.
        if (id.endsWith('/renderer/src/SettingsPage.tsx')) {
          return code.replace("const [key, setKey] = useState('')","const [key, setKey] = useState('sample-only')")
            .replace('aria-label="Key" type="password"', 'aria-label="Key" title="Sample key" readOnly type="password"')
            .replace('Saved encrypted on this computer. The service bills you for what Togle uses.', 'Sample key for this preview. Nothing is sent or saved.')
        }
      }
    },react()],
    resolve: {
      dedupe:['react','react-dom'],
      alias: {
        '@app-feed':source(name==='desktop'?'src/renderer/src/ScheduledJobs.tsx':'mobile/src/TaskViews.tsx'),
        '@shared':source('src/shared'),
        '@preview':here,
        '@app':source('src/renderer/src'),
        '@mobile':source('mobile/src'),
        electron:local('fixtures/bridge.js'),
        'node:crypto':local('fixtures/bridge.js'),
        'react-native-safe-area-context':local('fixtures/mobile.jsx'),
        'react-native':local('fixtures/native.js')
      }
    },
    build: {
      target:'es2022', outDir:local('out'), emptyOutDir:false, reportCompressedSize:false,
      lib:{entry:local(name+'.jsx'),name:'ToglePreview',formats:['iife'],fileName:()=>name+'.js',cssFileName:name},
      rolldownOptions:{ output:{codeSplitting:false} }
    }
  })
}
