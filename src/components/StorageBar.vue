<script setup lang="ts">
import { computed, onActivated, onMounted } from 'vue'
import { formatSize, useStorage } from '@/composables/useStorage'

const props = withDefaults(defineProps<{ compact?: boolean }>(), { compact: false })

const { usage, clipShare, otherShare, load } = useStorage()

/** Tiny amounts would vanish at real scale; keep a sliver visible so the clips segment is findable. */
const clipWidth = computed(() => (usage.value?.clipBytes ? Math.max(clipShare.value, 0.8) : 0))
const lowSpace = computed(() => {
  const u = usage.value
  return !!u && u.driveTotal > 0 && u.driveFree / u.driveTotal < 0.1
})

onMounted(() => load())
onActivated(() => load())
</script>

<template>
  <div v-if="usage" class="min-w-0">
    <div class="mb-1.5 flex flex-wrap items-baseline gap-x-3 gap-y-0.5">
      <p class="text-sm font-black">
        <span class="text-[rgb(var(--accent-tint-rgb))]">{{ formatSize(usage.clipBytes) }}</span>
        <span class="font-semibold text-stone-400"> in {{ usage.clipCount }} clip{{ usage.clipCount === 1 ? '' : 's' }}</span>
      </p>
      <p class="text-xs text-stone-500">
        <span :class="{ 'font-bold text-amber-300': lowSpace }">{{ formatSize(usage.driveFree) }} free</span>
        of {{ formatSize(usage.driveTotal) }} on {{ usage.drive }}
        <template v-if="!props.compact && usage.bufferBytes > 0"> · Reclip buffer {{ formatSize(usage.bufferBytes) }}</template>
      </p>
    </div>

    <!-- Whole drive: this app's clips, everything else, then free space. -->
    <div
      class="flex h-2 w-full overflow-hidden rounded-full bg-white/[0.06]"
      role="img"
      :aria-label="`Clips take ${formatSize(usage.clipBytes)} of the ${formatSize(usage.driveTotal)} on ${usage.drive}, ${formatSize(usage.driveFree)} free`"
    >
      <div class="clips-fill h-full" :style="{ width: `${clipWidth}%` }" :title="`GetRekt clips: ${formatSize(usage.clipBytes)}`" />
      <div class="h-full bg-white/15" :style="{ width: `${otherShare}%` }" title="Everything else on this drive" />
    </div>

    <p v-if="!props.compact" class="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-stone-500">
      <span class="flex items-center gap-1.5"><span class="clips-fill size-2 rounded-full" />GetRekt clips</span>
      <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-white/15" />Other files</span>
      <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-white/[0.06]" />Free</span>
    </p>
  </div>
</template>

<style scoped>
.clips-fill {
  background: linear-gradient(90deg, rgb(var(--accent-rgb)) 0%, rgb(var(--accent-tint-rgb)) 100%);
}
</style>
