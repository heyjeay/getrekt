<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useUpdates } from '@/composables/useUpdates'

const { available, installing, progress, percent, error, install } = useUpdates()

const label = computed(() => {
  if (progress.value?.phase === 'installing') return 'Installing…'
  if (installing.value) return percent.value === null ? 'Downloading…' : `Updating ${percent.value}%`
  return `Update v${available.value?.version}`
})
const title = computed(() =>
  error.value && !installing.value
    ? `Update failed: ${error.value}. Click to try again.`
    : `GetRekt v${available.value?.version} is ready. Click to install and relaunch.`,
)
</script>

<template>
  <!-- Only exists while an update is waiting: one click downloads, installs and relaunches. -->
  <Transition name="pill">
    <button
      v-if="available"
      type="button"
      :disabled="installing"
      :title="title"
      :aria-label="title"
      class="update-pill relative flex h-8 shrink-0 items-center gap-1.5 overflow-hidden rounded-full px-3 text-[11px] font-black tracking-wide text-white uppercase transition-transform outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 active:scale-95 disabled:cursor-default sm:h-9"
      @click="install"
    >
      <!-- Download progress fills the pill from the left. -->
      <span
        v-if="installing"
        class="absolute inset-y-0 left-0 bg-white/20 transition-[width] duration-300"
        :style="{ width: progress?.phase === 'installing' ? '100%' : `${percent ?? 0}%` }"
        aria-hidden="true"
      />
      <AppIcon :name="installing ? 'refresh' : 'upload'" :size="13" :stroke="2.6" class="relative" :class="{ 'animate-spin': installing }" />
      <span class="relative hidden whitespace-nowrap sm:inline">{{ label }}</span>
    </button>
  </Transition>
</template>

<style scoped>
.update-pill {
  background: linear-gradient(180deg, #3b9bff 0%, #1f6fe0 100%);
  box-shadow:
    0 0 0 1px rgb(255 255 255 / 0.12) inset,
    0 6px 18px rgb(31 111 224 / 0.35);
}
.update-pill:not(:disabled):hover {
  filter: brightness(1.08);
}

.pill-enter-active,
.pill-leave-active {
  transition:
    opacity 220ms ease,
    transform 320ms cubic-bezier(0.34, 1.56, 0.64, 1);
}
.pill-enter-from,
.pill-leave-to {
  opacity: 0;
  transform: scale(0.6);
}
</style>
