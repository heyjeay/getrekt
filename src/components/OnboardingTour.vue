<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon, { type IconName } from './icons/AppIcon.vue'
import ReclipIcon from './icons/ReclipIcon.vue'
import PlatformIcon from './icons/PlatformIcon.vue'
import { keycaps, useSettings } from '@/composables/useSettings'

/** Shown once, the first time GetRekt opens. Settings → Support brings it back. */
const { settings, save } = useSettings()
const router = useRouter()

const step = ref(0)
const saving = ref(false)

const reclipKey = computed(() => keycaps(settings.value.hotkeys.replay).join(' + '))
const recordKey = computed(() => keycaps(settings.value.hotkeys.record).join(' + '))

interface Step {
  icon?: IconName
  reclip?: boolean
  platforms?: boolean
  title: string
  lines: string[]
  /** Optional jump into the app, shown as a secondary button. */
  action?: { label: string; to: string }
}

const steps = computed<Step[]>(() => [
  {
    reclip: true,
    title: 'GetRekt records while you play',
    lines: [
      `It keeps the last ${settings.value.replaySeconds} seconds in the background. Nothing is saved until you ask for it.`,
      `Press ${reclipKey.value} the moment something good happens and it becomes a clip.`,
    ],
  },
  {
    icon: 'record',
    title: 'Or record a whole session',
    lines: [
      `Press ${recordKey.value} to start and stop a full recording.`,
      'The pill at the top of the screen shows what GetRekt is doing. It never appears in your clips.',
    ],
  },
  {
    icon: 'sparkle',
    title: 'It finds your game by itself',
    lines: [
      'Auto detect in the header follows whatever game you launch, and you can pick a window or a screen instead.',
      'The same menu sets what you record: game audio only, everything you hear, and your mic.',
    ],
  },
  {
    icon: 'scissors',
    title: 'Edit, caption, find the best bits',
    lines: [
      'Open a clip and hit Edit: trim, split, filters, crop to 9:16 for phones.',
      'Captions are made on your PC, and long recordings get their loudest, funniest moments marked for you.',
    ],
  },
  {
    platforms: true,
    title: 'Post it without leaving GetRekt',
    lines: [
      'Share gives you a ready-made title and hashtags for TikTok, YouTube Shorts, Reels, YouTube, X and Discord.',
      'Connect YouTube, TikTok or a Discord channel and post straight from here, or turn on Auto-post and say “clip that”.',
    ],
    action: { label: 'Set up posting', to: '/settings#social' },
  },
  {
    icon: 'comment',
    title: 'That’s it. Go make clips',
    lines: [
      `Everything lives in Settings: hotkeys, quality, where clips are saved.`,
      'If something breaks, Settings → Support exports a log you can send us, and this tour is there too.',
    ],
  },
])

const current = computed(() => steps.value[step.value])
const last = computed(() => step.value === steps.value.length - 1)

async function finish(to?: string) {
  if (saving.value) return
  saving.value = true
  try {
    await save({ onboardingSeen: true })
    if (to) router.push(to)
  } finally {
    saving.value = false
  }
}

function next() {
  if (last.value) finish()
  else step.value++
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') finish()
  if (event.key === 'ArrowRight' || event.key === 'Enter') next()
  if (event.key === 'ArrowLeft' && step.value > 0) step.value--
}

onMounted(() => window.addEventListener('keydown', onKey))
onUnmounted(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="fixed inset-0 z-[60] grid place-items-center bg-black/70 p-4 backdrop-blur-sm" role="dialog" aria-modal="true" aria-label="Welcome to GetRekt">
    <div class="gr-surface w-[min(560px,100%)] overflow-hidden rounded-3xl">
      <div class="flex flex-col items-center px-7 pt-9 pb-6 text-center">
        <span class="mb-5 grid size-16 place-items-center rounded-3xl bg-[rgb(var(--accent-rgb)/0.12)]">
          <ReclipIcon v-if="current.reclip" :size="34" />
          <span v-else-if="current.platforms" class="flex -space-x-2">
            <PlatformIcon id="tiktok" :size="28" />
            <PlatformIcon id="youtube" :size="28" />
            <PlatformIcon id="discord" :size="28" />
          </span>
          <AppIcon v-else :name="current.icon ?? 'sparkle'" :size="30" class="text-[rgb(var(--accent-tint-rgb))]" />
        </span>

        <p class="gr-label mb-1.5">Step {{ step + 1 }} of {{ steps.length }}</p>
        <h2 class="text-2xl font-black tracking-tight">{{ current.title }}</h2>
        <p v-for="line in current.lines" :key="line" class="mt-2.5 max-w-sm text-[15px] leading-7 text-stone-300">{{ line }}</p>

        <button
          v-if="current.action"
          type="button"
          class="gr-fill-muted mt-5 rounded-xl px-4 py-2.5 text-xs font-bold"
          @click="finish(current.action.to)"
        >
          {{ current.action.label }}
        </button>
      </div>

      <footer class="flex items-center gap-3 border-t border-white/[0.06] px-5 py-4">
        <button type="button" class="text-xs font-bold text-stone-400 transition hover:text-white" @click="finish()">Skip</button>
        <div class="mx-auto flex gap-1.5" aria-hidden="true">
          <span
            v-for="(_, i) in steps"
            :key="i"
            class="size-1.5 rounded-full transition-colors"
            :class="i === step ? 'bg-[rgb(var(--accent-rgb))]' : 'bg-white/20'"
          />
        </div>
        <button v-if="step > 0" type="button" class="btn gr-fill-muted" @click="step--">Back</button>
        <button type="button" class="btn gr-fill-soft gr-shine" :disabled="saving" @click="next">
          {{ last ? 'Start clipping' : 'Next' }}
        </button>
      </footer>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.btn {
  @apply h-9 rounded-xl px-4 text-xs font-bold transition-all active:scale-95 disabled:opacity-60;
}
</style>
