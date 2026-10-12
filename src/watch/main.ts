import { createApp } from 'vue'
import WatchApp from './WatchApp.vue'
import { watchRouter } from './router'
import '../style.css'

// The page a friend's browser loads straight from the sharer's PC. No Tauri here: it talks to that
// PC over plain HTTP and WebSocket, same as a friend's GetRekt app does.
createApp(WatchApp).use(watchRouter).mount('#app')
