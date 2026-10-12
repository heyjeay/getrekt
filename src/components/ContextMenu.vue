<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useContextMenu } from '@/composables/useContextMenu'

/** The right-click menu, in place of the webview's own. One of these, used by the whole app. */
const { menu, close } = useContextMenu()
const panel = ref<HTMLElement>()
const at = ref({ x: 0, y: 0 })

/** Nudged back on screen when it's opened near an edge. */
watch(
  menu,
  async (open) => {
    if (!open) return
    at.value = { x: open.x, y: open.y }
    await new Promise((settle) => requestAnimationFrame(settle))
    const box = panel.value?.getBoundingClientRect()
    if (!box) return
    at.value = {
      x: Math.min(open.x, window.innerWidth - box.width - 8),
      y: Math.min(open.y, window.innerHeight - box.height - 8),
    }
  },
  { immediate: true },
)

const style = computed(() => ({ left: `${at.value.x}px`, top: `${at.value.y}px` }))

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') close()
}

function pick(item: { action: () => void }) {
  close()
  item.action()
}

onMounted(() => {
  window.addEventListener('keydown', onKey)
  // Anything else that happens puts it away: a click, a scroll, another window taking over.
  window.addEventListener('scroll', close, true)
  window.addEventListener('blur', close)
})
onUnmounted(() => {
  window.removeEventListener('keydown', onKey)
  window.removeEventListener('scroll', close, true)
  window.removeEventListener('blur', close)
})
</script>

<template>
  <Teleport to="body">
    <!-- Catches the click that closes it, over everything including the viewer. -->
    <div v-if="menu" class="fixed inset-0 z-[70]" @pointerdown="close" @contextmenu.prevent="close">
      <Transition name="pop" appear>
        <div
          ref="panel"
          class="fixed min-w-48 rounded-2xl border border-white/[0.08] bg-[rgb(var(--surface-2-rgb))]/95 p-1.5 shadow-[0_18px_50px_rgba(0,0,0,0.6)] backdrop-blur-xl"
          :style="style"
          role="menu"
          @pointerdown.stop
        >
          <template v-for="(item, i) in menu.items" :key="i">
            <div v-if="item.apart" class="my-1 h-px bg-white/[0.07]" />
            <button
              type="button"
              role="menuitem"
              class="flex w-full items-center gap-2.5 rounded-xl px-3 py-2 text-left text-[13px] font-semibold transition"
              :class="item.danger ? 'text-rose-300 hover:bg-rose-500/15' : 'text-stone-200 hover:bg-white/[0.08] hover:text-white'"
              @click="pick(item)"
            >
              <AppIcon v-if="item.icon" :name="item.icon" :size="14" class="shrink-0 opacity-80" />
              {{ item.label }}
            </button>
          </template>
        </div>
      </Transition>
    </div>
  </Teleport>
</template>

<style scoped>
.pop-enter-active {
  transition:
    opacity 120ms ease,
    transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
}
.pop-enter-from {
  opacity: 0;
  transform: scale(0.96) translateY(-4px);
}

@media (prefers-reduced-motion: reduce) {
  .pop-enter-from {
    transform: none;
  }
}
</style>
