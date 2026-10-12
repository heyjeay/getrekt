<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useVoice, type VoiceTake } from '@/composables/useVoice'
import type { VoiceProfile } from '@/composables/useSettings'
import { log } from '@/config'

/**
 * "Teach GetRekt your voice": say "clip that" six times, from three distances. Mid-game nobody talks
 * into the mic from up close, so the far takes matter most: they set how quiet and how far away you
 * can be, and whatever the model mishears from there is learned as yours.
 */
const emit = defineEmits<{ close: []; saved: [profile: VoiceProfile] }>()
const voice = useVoice()

const WANTED = 6
/** Takes asked for at each distance. */
const PER_STAGE = 2
const stages = [
  { title: 'Say “clip that”', hint: 'Normally, the way you’d say it at your desk.' },
  { title: 'Now lean back', hint: 'Sit back in your chair, like you do mid-game.' },
  { title: 'Now from further away', hint: 'From wherever you end up while playing, or turned away from the mic.' },
]
/** The backend won't save fewer (voice::MIN_TAKES). */
const ENOUGH = 3
/** No take for this long: probably the wrong mic, so say so. */
const QUIET_HINT_MS = 9000

const phase = ref<'intro' | 'listening' | 'saving' | 'done'>('intro')
const takes = ref<VoiceTake[]>([])
const profile = ref<VoiceProfile | null>(null)
const error = ref('')
const quiet = ref(false)

let unlisten: (() => void) | undefined
let quietTimer: number | undefined
let training = false

const usable = computed(() => takes.value.filter((t) => t.verdict !== 'notIt').length)
const learned = computed(() => [...new Set(takes.value.flatMap((t) => (t.phrase ? [t.phrase] : [])))])
const missedLast = computed(() => takes.value.at(-1)?.verdict === 'notIt')
const stage = computed(() => stages[Math.min(Math.floor(usable.value / PER_STAGE), stages.length - 1)])
const far = computed(() => usable.value >= PER_STAGE * 2)
/** Two misses in a row from the far spot: it can't make the words out from there. */
const lostFromFar = computed(() => far.value && takes.value.slice(-2).length === 2 && takes.value.slice(-2).every((t) => t.verdict === 'notIt'))

function armQuietHint() {
  clearTimeout(quietTimer)
  quiet.value = false
  quietTimer = window.setTimeout(() => (quiet.value = true), QUIET_HINT_MS)
}

async function start() {
  error.value = ''
  takes.value = []
  try {
    unlisten = await voice.startTraining(onTake)
    training = true
    phase.value = 'listening'
    armQuietHint()
  } catch (e) {
    error.value = String(e)
  }
}

function onTake(take: VoiceTake) {
  takes.value = [...takes.value, take]
  armQuietHint()
  if (usable.value >= WANTED) finish()
}

async function finish() {
  if (phase.value !== 'listening') return
  phase.value = 'saving'
  clearTimeout(quietTimer)
  try {
    profile.value = await voice.finishTraining(true)
    training = false
    if (profile.value) emit('saved', profile.value)
    phase.value = 'done'
  } catch (e) {
    error.value = String(e)
    phase.value = 'listening'
  } finally {
    unlisten?.()
    unlisten = undefined
  }
}

async function close() {
  emit('close')
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') close()
}

onMounted(() => window.addEventListener('keydown', onKey))
onUnmounted(() => {
  window.removeEventListener('keydown', onKey)
  clearTimeout(quietTimer)
  unlisten?.()
  // Closed part-way: throw the takes away and put the voice command back how it was.
  if (training) voice.finishTraining(false).catch((e) => log('voice setup cancel failed', e))
})
</script>

<template>
  <div class="fixed inset-0 z-50 grid place-items-center bg-black/60 p-4 backdrop-blur-sm" @click.self="close">
    <section role="dialog" aria-labelledby="voice-setup-title" class="gr-surface w-full max-w-md rounded-3xl !bg-[rgb(var(--surface-2-rgb))] p-6">
      <header class="mb-4 flex items-start gap-3">
        <div class="gr-fill-soft grid size-10 shrink-0 place-items-center rounded-2xl">
          <AppIcon name="mic" :size="18" />
        </div>
        <div class="min-w-0 flex-1">
          <h2 id="voice-setup-title" class="text-lg font-black tracking-tight">Teach GetRekt your voice</h2>
          <p class="text-xs text-stone-400">Takes about 30 seconds. Your voice isn’t recorded or sent anywhere.</p>
        </div>
        <button type="button" aria-label="Close" class="grid size-8 place-items-center rounded-xl text-stone-400 hover:bg-white/10 hover:text-white" @click="close">
          <AppIcon name="close" :size="15" />
        </button>
      </header>

      <!-- Intro -->
      <template v-if="phase === 'intro'">
        <p class="text-sm leading-6 text-stone-300">
          Say <b class="text-white">“clip that”</b> six times: twice normally, twice leaning back, and twice from wherever you are mid-game.
          GetRekt learns how quiet and how far away you can be, and how your voice sounds from there, so it stops missing you.
        </p>
        <p class="mt-2 text-xs text-stone-500">Nothing gets clipped while you do this.</p>
        <button type="button" class="btn gr-fill-soft gr-shine mt-5 w-full" @click="start">Start</button>
      </template>

      <!-- Listening -->
      <template v-else-if="phase === 'listening' || phase === 'saving'">
        <div class="flex flex-col items-center py-2 text-center">
          <span class="relative mb-3 grid size-16 place-items-center rounded-full bg-[rgb(var(--accent-rgb)/0.14)]">
            <span class="absolute inset-0 animate-ping rounded-full bg-[rgb(var(--accent-rgb)/0.18)]" aria-hidden="true" />
            <AppIcon name="mic" :size="26" class="text-[rgb(var(--accent-tint-rgb))]" />
          </span>
          <p class="text-base font-bold">{{ usable < WANTED ? stage.title : 'Got it' }}</p>
          <p v-if="usable < WANTED" class="mt-1 max-w-xs text-xs text-stone-400">{{ stage.hint }}</p>
          <div class="mt-3 flex gap-3" aria-label="Takes">
            <span v-for="s in stages.length" :key="s" class="flex gap-1.5">
              <span
                v-for="i in PER_STAGE"
                :key="i"
                class="size-2.5 rounded-full transition-colors"
                :class="(s - 1) * PER_STAGE + i <= usable ? 'bg-[rgb(var(--accent-rgb))]' : 'bg-white/15'"
              />
            </span>
          </div>
          <p class="mt-2 text-[11px] text-stone-500">{{ usable }} of {{ WANTED }}</p>
        </div>

        <ul v-if="takes.length" class="mt-3 max-h-40 space-y-1.5 overflow-y-auto" aria-live="polite">
          <li
            v-for="(take, i) in [...takes].reverse()"
            :key="takes.length - i"
            class="flex items-center gap-2.5 rounded-xl bg-white/[0.03] px-3 py-2 text-xs"
          >
            <AppIcon
              :name="take.verdict === 'notIt' ? 'close' : 'check'"
              :size="13"
              :class="take.verdict === 'notIt' ? 'text-rose-300' : 'text-[#3ddc84]'"
            />
            <span class="min-w-0 flex-1 truncate">
              Heard <b class="font-semibold text-white">“{{ take.heard || '…' }}”</b>
            </span>
            <span class="shrink-0 text-[11px] text-stone-500">
              {{ take.verdict === 'understood' ? 'understood' : take.verdict === 'learned' ? 'learning it' : 'didn’t count' }}
            </span>
          </li>
        </ul>

        <p v-if="lostFromFar" class="mt-2 text-[11px] text-stone-400">
          From there it can’t make the words out. Come a little closer, or try a different mic in <b>Listen on</b>.
        </p>
        <p v-else-if="missedLast" class="mt-2 text-[11px] text-stone-400">That didn’t sound like “clip that”. Say it again.</p>
        <p v-else-if="quiet && far" class="mt-2 text-[11px] text-stone-400">
          Nothing is getting through from there. Your mic, or a noise gate like SteelSeries Sonar’s, may be cutting you out. A desk mic in
          <b>Listen on</b> hears further.
        </p>
        <p v-else-if="quiet" class="mt-2 text-[11px] text-stone-400">
          Not hearing anything? Check that <b>Listen on</b> is the mic you talk into, and that it isn’t muted.
        </p>

        <div class="mt-5 flex gap-2">
          <button type="button" class="btn gr-fill-muted flex-1" @click="close">Cancel</button>
          <button type="button" class="btn gr-fill-soft gr-shine flex-1" :disabled="usable < ENOUGH || phase === 'saving'" @click="finish">
            {{ phase === 'saving' ? 'Saving…' : usable < ENOUGH ? `Save (${usable}/${ENOUGH})` : 'Save' }}
          </button>
        </div>
      </template>

      <!-- Done -->
      <template v-else>
        <div class="flex flex-col items-center py-2 text-center">
          <span class="mb-3 grid size-14 place-items-center rounded-full bg-[#3ddc84]/15">
            <AppIcon name="check" :size="24" class="text-[#3ddc84]" />
          </span>
          <p class="text-base font-bold">GetRekt knows your voice now</p>
        </div>
        <ul class="mt-3 space-y-2 text-sm text-stone-300">
          <li v-if="profile && profile.speechOverFloorDb < 12" class="flex gap-2">
            <AppIcon name="volume" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            It picks you up from further away now, and when you say it quietly.
          </li>
          <li v-else-if="profile && profile.speechMinDb < -48" class="flex gap-2">
            <AppIcon name="volume" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            It hears you now even when you say it quietly.
          </li>
          <li v-else class="flex gap-2">
            <AppIcon name="volume" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            You came through loud and clear, so the volume didn’t need changing.
          </li>
          <li v-if="learned.length" class="flex gap-2">
            <AppIcon name="sparkle" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            <span>
              Your “clip that” sometimes comes out as
              <b class="text-white">{{ learned.map((p) => `“${p}”`).join(', ') }}</b>. That counts now too, for you only.
            </span>
          </li>
          <li v-else class="flex gap-2">
            <AppIcon name="sparkle" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            It understood you every time, so there was nothing new to learn.
          </li>
        </ul>
        <button type="button" class="btn gr-fill-soft gr-shine mt-5 w-full" @click="close">Done</button>
      </template>

      <p v-if="error" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-3 py-2 text-xs text-rose-300">{{ error }}</p>
    </section>
  </div>
</template>

<style scoped>
@reference '../style.css';

.btn {
  @apply h-10 rounded-xl px-4 text-sm font-bold transition-all active:scale-95 disabled:opacity-50;
}
</style>
