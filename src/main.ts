import { createApp } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import App from './App.vue'
import { router, routeForWindow } from './router'
import { log } from './config'
import { appLog, captureErrors } from './logger'
import { installRipples } from './ripple'
import './style.css'

async function boot() {
  // One bundle serves every window; the Tauri window label decides which screen it shows.
  const label = getCurrentWindow().label
  const start = routeForWindow(label)
  if (label !== 'main') document.documentElement.classList.add('overlay')
  log('booting window', label, '->', start)
  captureErrors(label)
  installRipples()

  const app = createApp(App).use(router)
  app.config.errorHandler = (error, _instance, info) => {
    appLog('error', `${label}: ${String(error)} (${info})`)
    console.error(error)
  }
  await router.replace(start)
  await router.isReady()
  app.mount('#app')
}

boot()

/**
 * The webview's own right-click menu is a browser's menu — Back, Refresh, Save as — which has
 * nothing to do with GetRekt. It's turned off so the app's own menus can take its place, except
 * over text, where cut and paste are the whole point.
 */
window.addEventListener('contextmenu', (event) => {
  const on = event.target as HTMLElement | null
  const typing = on?.closest('input, textarea, [contenteditable="true"]')
  if (!typing && !window.getSelection()?.toString()) event.preventDefault()
})
