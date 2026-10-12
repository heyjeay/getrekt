<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { formatClock } from '@/composables/useRecorder'
import { formatSize } from '@/composables/useStorage'

/** Enough of a clip to draw a card: a local recording or one shared from another PC. */
export interface CardClip {
  title: string
  durationMs: number
  isGame: boolean
  source: string
  createdAt: number
  posted?: boolean
  /** Starred; absent for clips streamed from someone else's PC. */
  starred?: boolean
  /** File size; absent for clips streamed from someone else's PC. */
  bytes?: number
  /** Smart highlights found in it. */
  highlights?: number
}

// `actions` (show in folder, delete) only make sense for clips on this PC.
const props = withDefaults(defineProps<{ clip: CardClip; thumbUrl?: string; actions?: boolean }>(), { thumbUrl: '', actions: true })
const emit = defineEmits<{ open: []; reveal: []; delete: []; share: [] }>()

// Two-step delete instead of a modal: first click arms, second confirms.
const armed = ref(false)
let disarm: number | undefined

function onDelete() {
  if (armed.value) {
    clearTimeout(disarm)
    emit('delete')
    return
  }
  armed.value = true
  disarm = window.setTimeout(() => (armed.value = false), 3000)
}

const when = computed(() => {
  const minutes = Math.round((Date.now() - props.clip.createdAt) / 60_000)
  if (minutes < 1) return 'Just now'
  if (minutes < 60) return `${minutes}m ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `${hours}h ago`
  const days = Math.round(hours / 24)
  if (days < 7) return `${days}d ago`
  return new Date(props.clip.createdAt).toLocaleDateString([], { day: 'numeric', month: 'short' })
})

onUnmounted(() => clearTimeout(disarm))
</script>

<template>
  <article class="group relative">
    <button
      type="button"
      class="card gr-card block w-full rounded-3xl p-1.5 text-left transition-all duration-300 outline-none group-hover:-translate-y-1 focus-visible:ring-2 focus-visible:ring-[rgb(var(--accent-tint-rgb)/0.7)]"
      :aria-label="`Open ${props.clip.title}`"
      @click="emit('open')"
    >
      <div class="relative aspect-video overflow-hidden rounded-[20px] bg-black">
        <img
          v-if="props.thumbUrl"
          :src="props.thumbUrl"
          alt=""
          loading="lazy"
          draggable="false"
          class="size-full object-cover transition-transform duration-500 group-hover:scale-[1.04]"
        />
        <div v-else class="grid size-full place-items-center bg-[rgb(var(--surface-2-rgb))] text-stone-600">
          <AppIcon name="clips" :size="34" />
        </div>

        <div class="absolute inset-0 bg-gradient-to-t from-black/60 via-transparent to-transparent" />

        <span
          class="gr-fill-soft absolute top-1/2 left-1/2 grid size-12 -translate-x-1/2 -translate-y-1/2 scale-90 place-items-center rounded-full opacity-80 shadow-[0_10px_30px_rgba(0,0,0,0.5)] transition-all duration-300 group-hover:scale-100 group-hover:opacity-100"
          aria-hidden="true"
        >
          <AppIcon name="play" :size="20" filled :stroke="0" />
        </span>

        <!-- Starred: visible in the grid, not only in the viewer. -->
        <span
          v-if="props.clip.starred"
          class="absolute top-2.5 right-2.5 grid size-6 place-items-center rounded-full bg-black/60 text-amber-300 backdrop-blur-md"
          title="Starred"
        >
          <AppIcon name="star" :size="12" filled :stroke="0" />
        </span>

        <span
          v-if="props.clip.posted"
          class="absolute top-2.5 left-2.5 flex items-center gap-1 rounded-full bg-black/60 px-2 py-0.5 text-[10px] font-black tracking-wider text-go uppercase backdrop-blur-md"
        >
          <AppIcon name="check" :size="10" :stroke="3" />
          Posted
        </span>

        <span class="absolute right-2.5 bottom-2.5 flex items-center gap-1.5">
          <span
            v-if="props.clip.highlights"
            class="flex items-center gap-1 rounded-md bg-[rgb(var(--accent-rgb)/0.85)] px-1.5 py-0.5 text-[11px] font-black text-white backdrop-blur-md"
            :title="`${props.clip.highlights} highlight${props.clip.highlights === 1 ? '' : 's'} found`"
          >
            <AppIcon name="sparkle" :size="11" :stroke="2.4" />
            {{ props.clip.highlights }}
          </span>
          <span class="rounded-md bg-black/70 px-1.5 py-0.5 text-[11px] font-bold tabular-nums backdrop-blur-md">
            {{ formatClock(props.clip.durationMs) }}
          </span>
        </span>
      </div>

      <div class="flex items-center gap-3 px-2 pt-2.5 pb-1.5">
        <span
          class="grid size-8 shrink-0 place-items-center rounded-xl"
          :class="props.clip.isGame ? 'bg-[rgb(var(--accent-rgb)/0.15)] text-[rgb(var(--accent-tint-rgb))]' : 'bg-white/[0.05] text-stone-400'"
        >
          <AppIcon :name="props.clip.isGame ? 'gamepad' : 'monitor'" :size="15" />
        </span>
        <div class="min-w-0 flex-1">
          <p class="truncate text-sm font-bold">{{ props.clip.title }}</p>
          <p class="truncate text-[11px] text-stone-500">
            {{ props.clip.source || 'Recording' }} · {{ when }}<template v-if="props.clip.bytes"> · {{ formatSize(props.clip.bytes) }}</template>
          </p>
        </div>
      </div>
    </button>

    <div
      v-if="props.actions"
      class="absolute top-3.5 right-3.5 flex gap-1.5 opacity-0 transition-all duration-200 group-focus-within:opacity-100 group-hover:-translate-y-1 group-hover:opacity-100"
    >
      <button
        type="button"
        aria-label="Copy a share link"
        title="Copy a link anyone can watch it on, streamed from this PC"
        class="grid size-8 place-items-center rounded-xl bg-black/60 text-stone-200 backdrop-blur-md transition hover:bg-black/80 hover:text-white"
        @click="emit('share')"
      >
        <AppIcon name="send" :size="14" />
      </button>
      <button
        type="button"
        aria-label="Show in folder"
        title="Show in folder"
        class="grid size-8 place-items-center rounded-xl bg-black/60 text-stone-200 backdrop-blur-md transition hover:bg-black/80 hover:text-white"
        @click="emit('reveal')"
      >
        <AppIcon name="folder" :size="14" />
      </button>
      <button
        type="button"
        :aria-label="armed ? 'Confirm delete' : 'Delete'"
        :title="armed ? 'Click again to move to Recycle Bin' : 'Delete'"
        class="flex h-8 items-center gap-1.5 rounded-xl px-2 backdrop-blur-md transition"
        :class="armed ? 'bg-rose-500/90 text-white' : 'bg-black/60 text-stone-200 hover:bg-black/80 hover:text-white'"
        @click="onDelete"
      >
        <AppIcon name="trash" :size="14" />
        <span v-if="armed" class="pr-0.5 text-[11px] font-bold">Delete?</span>
      </button>
    </div>
  </article>
</template>

<style scoped>
/* Ember glow instead of a grey drop shadow, so the lift reads as light. */
.group:hover .card {
  border-color: rgb(var(--accent-rgb) / 0.28);
  box-shadow:
    inset 0 1px 0 0 rgba(255, 255, 255, 0.05),
    0 18px 40px -18px rgb(var(--accent-rgb) / 0.22);
}
</style>
