import { createApp } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import App from './App.vue'
import { router, routeForWindow } from './router'
import { log } from './config'
import './style.css'

async function boot() {
  // One bundle serves every window; the Tauri window label decides which screen it shows.
  const label = getCurrentWindow().label
  const start = routeForWindow(label)
  if (label !== 'main') document.documentElement.classList.add('overlay')
  log('booting window', label, '->', start)

  const app = createApp(App).use(router)
  await router.replace(start)
  await router.isReady()
  app.mount('#app')
}

boot()
