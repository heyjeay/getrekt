<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { UnlistenFn } from '@tauri-apps/api/event'

// Drawn by the app so the caption buttons share the header's material instead of looking bolted on.
const win = getCurrentWindow()
const maximized = ref(false)
let unlisten: UnlistenFn | undefined
let disposed = false

const sync = async () => {
  maximized.value = await win.isMaximized()
}

onMounted(async () => {
  sync()
  // Also maximised by double-clicking the bar or snapping to a screen edge.
  const off = await win.onResized(sync)
  if (disposed) off()
  else unlisten = off
})

onUnmounted(() => {
  disposed = true
  unlisten?.()
})
</script>

<template>
  <div class="flex shrink-0 items-center gap-1 pl-1">
    <button class="cap-btn" aria-label="Minimise" @click="win.minimize()">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0.5 5h9" /></svg>
    </button>
    <button class="cap-btn" :aria-label="maximized ? 'Restore' : 'Maximise'" @click="win.toggleMaximize()">
      <svg v-if="!maximized" viewBox="0 0 10 10" aria-hidden="true">
        <rect x="0.9" y="0.9" width="8.2" height="8.2" rx="1.4" />
      </svg>
      <svg v-else viewBox="0 0 10 10" aria-hidden="true">
        <rect x="0.9" y="2.6" width="6.5" height="6.5" rx="1.3" />
        <path d="M3.2 2.4V2a1.3 1.3 0 0 1 1.3-1.3h3.2A1.3 1.3 0 0 1 9.1 2v3.2A1.3 1.3 0 0 1 7.8 6.5h-.4" />
      </svg>
    </button>
    <button class="cap-btn cap-btn--close" aria-label="Close to tray" @click="win.close()">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 1l8 8M9 1l-8 8" /></svg>
    </button>
  </div>
</template>

<style scoped>
.cap-btn {
  display: flex;
  width: 2rem;
  height: 2rem;
  align-items: center;
  justify-content: center;
  border-radius: 0.6rem;
  color: rgb(163 152 148);
  transition:
    background-color 140ms ease,
    color 140ms ease,
    transform 140ms ease;
}
.cap-btn svg {
  width: 10px;
  height: 10px;
  overflow: visible;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.cap-btn:hover {
  background: rgb(var(--accent-rgb) / 0.16);
  color: rgb(var(--accent-tint-rgb));
}
.cap-btn:active {
  transform: scale(0.92);
}
/* Close stays red: it is the one whose mistake costs something. */
.cap-btn--close:hover {
  background: rgb(244 63 94 / 0.2);
  color: rgb(253 164 175);
}
</style>
