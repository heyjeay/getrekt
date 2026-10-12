<script setup lang="ts">
import { ref } from 'vue'
import appIcon from '@/assets/brand/app-icon.png'
import HeaderTabs from './HeaderTabs.vue'
import SourcePicker from './SourcePicker.vue'
import RecordButton from './RecordButton.vue'
import FriendsButton from './FriendsButton.vue'
import ReplayButton from './ReplayButton.vue'
import UpdatePill from './UpdatePill.vue'
import { useUpdates } from '@/composables/useUpdates'
import WindowControls from './WindowControls.vue'

/** True while the capsule is announcing. Below lg the bar has no spare width, so the logo and
 *  actions step aside for the duration. The caption buttons never do: the window must stay closable. */
const notchOpen = ref(false)
/** Shown under the wordmark, so a tester can read their version off a screenshot. */
const { version } = useUpdates()
const stepAside = (open: boolean) =>
  open
    ? 'lg:opacity-100 lg:scale-100 lg:max-w-none lg:pointer-events-auto opacity-0 scale-90 max-w-0 overflow-hidden pointer-events-none'
    : 'max-w-none'
</script>

<template>
  <!-- The header IS the title bar: every empty stretch of it drags the window. -->
  <header
    class="nav-grad relative z-40 flex h-16 shrink-0 items-center gap-2 border-b border-white/[0.05] px-3 backdrop-blur-xl sm:gap-4 sm:px-5 lg:h-[72px]"
    data-tauri-drag-region
  >
    <!-- Equal-width rails either side, so the tabs land on the true centre of the window. -->
    <div class="nav-side justify-start" data-tauri-drag-region>
      <RouterLink
        :to="{ name: 'library' }"
        class="group flex shrink-0 items-center gap-2.5 rounded-xl transition-all duration-300 active:scale-95"
        :class="stepAside(notchOpen)"
        aria-label="GetRekt clips"
      >
        <img
          :src="appIcon"
          alt=""
          draggable="false"
          class="size-9 rounded-[12px] transition-transform duration-300 group-hover:scale-105 sm:size-11 sm:rounded-[14px]"
        />
        <!-- Held back to md: with tab labels arriving at sm, both don't fit a narrow window. -->
        <span class="hidden leading-none md:block">
          <span class="text-lg font-black tracking-tight lg:text-xl">
            GET<span class="wordmark-red">REKT</span>
          </span>
          <span v-if="version" class="mt-1 block text-[10px] font-bold tracking-[0.18em] text-stone-500 transition-colors group-hover:text-stone-400">
            v{{ version }}
          </span>
        </span>
      </RouterLink>
    </div>

    <HeaderTabs @expanded="notchOpen = $event" />

    <div class="nav-side justify-end gap-1.5 sm:gap-2.5" data-tauri-drag-region>
      <div class="flex shrink-0 items-center gap-1.5 transition-all duration-300 sm:gap-2.5" :class="stepAside(notchOpen)">
        <UpdatePill />
        <SourcePicker />
        <ReplayButton />
        <RecordButton />
        <FriendsButton />
      </div>
      <WindowControls />
    </div>
  </header>
</template>

<style scoped>
.nav-side {
  display: flex;
  align-items: center;
  flex: 1 1 0;
  /* Keeps a rail from spilling under the tabs in narrow windows. While announcing, the rails'
     children collapse to zero width, which takes max-content with them and frees the space. */
  min-width: max-content;
}

/* A gradient in its own right, so the bar reads as glass over the flares. */
.nav-grad {
  background: linear-gradient(180deg, rgb(var(--surface-2-rgb) / 0.92) 0%, rgb(var(--surface-1-rgb) / 0.75) 100%);
  box-shadow: 0 4px 28px rgba(0, 0, 0, 0.35);
}
</style>
