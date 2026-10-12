<script setup lang="ts">
import { computed, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import type { ShotFile } from '@/composables/useShots'

/** One screenshot in the Media grid: the picture, its size, and what you can do with it. */
const props = defineProps<{ shot: ShotFile; thumbUrl: string }>()
const emit = defineEmits<{ open: []; copy: []; reveal: []; delete: [] }>()

const confirming = ref(false)
const copied = ref(false)
let confirmTimer: number | undefined
let copiedTimer: number | undefined

const when = computed(() => {
  const date = new Date(props.shot.takenAt)
  const today = new Date()
  const sameDay = date.toDateString() === today.toDateString()
  return sameDay
    ? date.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
    : date.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
})

const size = computed(() => {
  const mb = props.shot.bytes / 1024 / 1024
  return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.round(props.shot.bytes / 1024)} KB`
})

function copy() {
  emit('copy')
  copied.value = true
  clearTimeout(copiedTimer)
  copiedTimer = window.setTimeout(() => (copied.value = false), 1600)
}

// Two clicks to delete, the same as clips.
function remove() {
  if (!confirming.value) {
    confirming.value = true
    confirmTimer = window.setTimeout(() => (confirming.value = false), 3000)
    return
  }
  clearTimeout(confirmTimer)
  confirming.value = false
  emit('delete')
}
</script>

<template>
  <article class="gr-card group overflow-hidden rounded-2xl">
    <button type="button" class="relative block w-full cursor-pointer" :aria-label="`Open ${shot.name}`" @click="emit('open')">
      <span class="block aspect-video w-full overflow-hidden bg-black/40">
        <img :src="thumbUrl" alt="" loading="lazy" class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]" />
      </span>
      <!-- Says at a glance which of the two this is, next to the clips' play button. -->
      <span
        class="absolute top-2 left-2 grid size-7 place-items-center rounded-full bg-black/60 text-white/90 backdrop-blur-md"
        title="Screenshot"
        aria-hidden="true"
      >
        <AppIcon name="image" :size="13" />
      </span>
      <span
        v-if="shot.starred"
        class="absolute top-2 right-2 grid size-6 place-items-center rounded-full bg-black/60 text-amber-300 backdrop-blur-md"
        title="Starred"
      >
        <AppIcon name="star" :size="12" filled :stroke="0" />
      </span>
      <!-- In the feed, said the same way a posted clip says it. -->
      <span
        v-if="shot.posted"
        class="absolute bottom-2 left-2 flex items-center gap-1 rounded-full bg-black/60 px-2 py-0.5 text-[10px] font-black tracking-wider text-go uppercase backdrop-blur-md"
      >
        <AppIcon name="check" :size="10" :stroke="3" />
        Posted
      </span>
      <span class="absolute right-2 bottom-2 rounded-md bg-black/75 px-1.5 py-0.5 font-mono text-[10px] font-bold text-white">
        {{ shot.width }}×{{ shot.height }}
      </span>
    </button>

    <div class="flex items-center gap-2 px-3 py-2.5">
      <div class="min-w-0 flex-1">
        <p class="truncate text-[13px] font-semibold">{{ when }}</p>
        <p class="truncate text-[11px] text-stone-500">{{ size }}</p>
      </div>
      <button type="button" :title="copied ? 'Copied' : 'Copy'" aria-label="Copy" class="act" @click="copy">
        <AppIcon :name="copied ? 'check' : 'stack'" :size="14" />
      </button>
      <button type="button" title="Show in folder" aria-label="Show in folder" class="act" @click="emit('reveal')">
        <AppIcon name="folder" :size="14" />
      </button>
      <button
        type="button"
        :title="confirming ? 'Click again to delete' : 'Delete'"
        aria-label="Delete"
        class="act"
        :class="confirming ? 'bg-rose-500/20 text-rose-300' : ''"
        @click="remove"
      >
        <AppIcon name="trash" :size="14" />
      </button>
    </div>
  </article>
</template>

<style scoped>
@reference '../style.css';

.act {
  @apply grid size-8 shrink-0 place-items-center rounded-xl text-stone-400 transition hover:bg-white/10 hover:text-white;
}
</style>
