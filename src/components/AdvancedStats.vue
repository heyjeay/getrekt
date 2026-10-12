<script setup lang="ts">
import { computed, toRef } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { formatBitrate, useClipStats, type LiveCapture } from '@/composables/useClipStats'
import { formatBytes } from '@/composables/useReplay'
import { formatClock } from '@/composables/useRecorder'

/** `sourceFps`: how fast the game drew while this was captured (clips from before v0.1.9 don't have it). */
const props = defineProps<{ clipId: string; open: boolean; sourceFps?: number | null }>()
const { stats, smoothness, live, error, measuring, measure } = useClipStats(toRef(props, 'clipId'), toRef(props, 'open'))

type Tone = 'good' | 'warn' | 'bad' | undefined
interface Tile {
  label: string
  value: string
  hint?: string
  tone?: Tone
}

const video = computed<Tile[]>(() => {
  const s = stats.value
  if (!s) return []
  const v = s.video
  const frameMs = v.fps > 0 ? 1000 / v.fps : 0
  // A gap of more than two frames is a visible hitch.
  const gapTone: Tone = !frameMs ? undefined : v.longestFrameMs <= frameMs * 2 + 1 ? 'good' : v.longestFrameMs <= 100 ? 'warn' : 'bad'
  return [
    { label: 'Resolution', value: `${v.width}×${v.height}`, hint: `${v.height}p` },
    { label: 'Frame rate', value: `${v.fps.toFixed(1)} fps`, hint: `${v.frames.toLocaleString()} frames` },
    { label: 'Video bitrate', value: formatBitrate(v.bitrateKbps), hint: v.codec },
    { label: 'Keyframes', value: v.keyframeIntervalMs ? `every ${(v.keyframeIntervalMs / 1000).toFixed(1)}s` : '—', hint: 'Seek points' },
    { label: 'Longest frame', value: `${v.longestFrameMs} ms`, hint: frameMs ? `Target ${frameMs.toFixed(1)} ms` : undefined, tone: gapTone },
  ]
})

const file = computed<Tile[]>(() => {
  const s = stats.value
  if (!s) return []
  const a = s.audio
  return [
    {
      label: 'Audio',
      value: a ? `${a.codec} · ${formatBitrate(a.bitrateKbps)}` : 'No audio',
      hint: a ? `${(a.sampleRate / 1000).toFixed(a.sampleRate % 1000 ? 1 : 0)} kHz · ${a.channels === 2 ? 'Stereo' : a.channels === 1 ? 'Mono' : `${a.channels} ch`}` : undefined,
    },
    { label: 'File size', value: formatBytes(s.fileBytes), hint: formatClock(s.durationMs, s.durationMs >= 3_600_000) },
    { label: 'Total bitrate', value: formatBitrate(s.totalBitrateKbps), hint: `${formatBytes((s.totalBitrateKbps * 1000 * 60) / 8)} per minute` },
  ]
})

const targetFps = computed(() => Math.round(stats.value?.video.fps ?? 60) || 60)

/** The game drew fewer frames than the clip's rate, so it, not the capture, set the smoothness. */
const gameLimited = computed(() => !!props.sourceFps && props.sourceFps < targetFps.value * 0.95)

// Still moments look like repeats but are fine; only duplicates (capture) and a slow game are real.
const verdict = computed(() => {
  const m = smoothness.value
  if (!m) return null
  const game = props.sourceFps
  if (game && game < targetFps.value * 0.75) return { text: 'Limited by the game', tone: 'bad' as Tone }
  if (game && game < targetFps.value * 0.95) return { text: 'Limited by the game', tone: 'warn' as Tone }
  if (m.duplicatedPercent > 5) return { text: 'Capture dropped frames', tone: 'bad' as Tone }
  if (m.duplicatedPercent > 2) return { text: 'A few dropped frames', tone: 'warn' as Tone }
  return { text: 'Smooth', tone: 'good' as Tone }
})

const smoothTiles = computed<Tile[]>(() => {
  const m = smoothness.value
  if (!m || !verdict.value) return []
  return [
    { label: 'Unique frames', value: `${m.uniqueFps.toFixed(1)} fps`, hint: `of ${targetFps.value}` },
    {
      // Copies of the frame before, written when no new frame came in time: a slow game or capture falling behind.
      label: 'Filled-in frames',
      value: `${m.duplicatedPercent.toFixed(1)}%`,
      hint: gameLimited.value ? 'The game didn’t draw one in time' : 'No new frame in time',
      tone: gameLimited.value ? 'warn' : m.duplicatedPercent <= 2 ? 'good' : m.duplicatedPercent <= 5 ? 'warn' : 'bad',
    },
    { label: 'Still moments', value: `${Math.max(0, m.repeatedPercent - m.duplicatedPercent).toFixed(1)}%`, hint: 'Nothing moved: normal' },
    { label: 'Longest freeze', value: `${m.longestFreezeMs} ms`, hint: `First ${Math.round(m.analyzedSeconds)}s checked` },
  ]
})

/** Whether the game or the capture is why a clip isn't smooth. */
const cause = computed(() => {
  const game = props.sourceFps
  if (!game) return null
  const target = targetFps.value
  if (game < target * 0.95) {
    return {
      tone: (game >= target * 0.75 ? 'warn' : 'bad') as Tone,
      text: `The game drew about ${Math.round(game)} fps while this was captured, so the clip can't be smoother than that. Lower the game's graphics settings or resolution for a steadier frame rate.`,
    }
  }
  const m = smoothness.value
  if (m && m.duplicatedPercent > 2) {
    return { tone: 'warn' as Tone, text: `The game ran at ${Math.round(game)} fps, but GetRekt had to fill in ${m.duplicatedPercent.toFixed(1)}% of frames: capture fell behind.` }
  }
  return { tone: 'good' as Tone, text: `The game ran at ${Math.round(game)} fps while this was captured.` }
})

const captures = computed(() =>
  [
    { kind: 'Recording', stats: live.value?.recording },
    { kind: 'Reclip buffer', stats: live.value?.replay },
  ].filter((c): c is { kind: string; stats: LiveCapture } => !!c.stats),
)

function captureTone(c: LiveCapture): Tone {
  const target = c.format?.fps ?? 60
  if (!c.encodedFps) return undefined
  return c.encodedFps >= target * 0.95 ? 'good' : c.encodedFps >= target * 0.75 ? 'warn' : 'bad'
}

const toneClass = (tone: Tone) =>
  tone === 'good' ? 'text-emerald-300' : tone === 'warn' ? 'text-amber-300' : tone === 'bad' ? 'text-[rgb(var(--accent-tint-rgb))]' : 'text-white'
</script>

<template>
  <div class="gr-card space-y-4 rounded-2xl p-4 sm:p-5">
    <p v-if="error" class="rounded-xl bg-[rgb(var(--accent-rgb)/0.12)] px-3 py-2 text-xs text-[rgb(var(--accent-tint-rgb))]">{{ error }}</p>

    <!-- The file -->
    <section>
      <p class="gr-label mb-2">Video quality</p>
      <div v-if="stats" class="grid grid-cols-2 gap-2 sm:grid-cols-3 xl:grid-cols-4">
        <div v-for="tile in [...video, ...file]" :key="tile.label" class="tile">
          <p class="tile-label">{{ tile.label }}</p>
          <p class="tile-value" :class="toneClass(tile.tone)">{{ tile.value }}</p>
          <p v-if="tile.hint" class="tile-hint">{{ tile.hint }}</p>
        </div>
      </div>
      <div v-else-if="!error" class="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <div v-for="i in 4" :key="i" class="tile h-[62px] animate-pulse" />
      </div>
    </section>

    <!-- How it plays -->
    <section>
      <div class="mb-2 flex items-center justify-between gap-3">
        <p class="gr-label">Smoothness</p>
        <span v-if="verdict" class="text-[11px] font-black" :class="toneClass(verdict.tone)">{{ verdict.text }}</span>
      </div>
      <p v-if="cause" class="mb-3 flex items-start gap-2 rounded-xl bg-white/[0.03] px-3 py-2.5 text-xs leading-relaxed text-stone-300">
        <AppIcon name="gamepad" :size="15" class="mt-px shrink-0" :class="toneClass(cause.tone)" />
        {{ cause.text }}
      </p>
      <template v-if="smoothness">
        <div class="grid grid-cols-2 gap-2 sm:grid-cols-4">
          <div v-for="tile in smoothTiles" :key="tile.label" class="tile">
            <p class="tile-label">{{ tile.label }}</p>
            <p class="tile-value" :class="toneClass(tile.tone)">{{ tile.value }}</p>
            <p v-if="tile.hint" class="tile-hint">{{ tile.hint }}</p>
          </div>
        </div>
        <!-- Unique frames in each second; a full bar is every frame different. -->
        <div class="mt-3 flex h-14 items-end gap-[3px]" role="img" :aria-label="`Unique frames per second, out of ${targetFps}`">
          <div
            v-for="(count, second) in smoothness.perSecond"
            :key="second"
            class="min-w-0 flex-1 rounded-t-[3px]"
            :class="count >= targetFps * 0.9 ? 'bg-emerald-400/70' : count >= targetFps * 0.7 ? 'bg-amber-400/70' : 'bg-[rgb(var(--accent-rgb)/0.8)]'"
            :style="{ height: `${Math.max(6, Math.min(100, (count / targetFps) * 100))}%` }"
            :title="`${second}s: ${count} unique frames`"
          />
        </div>
        <p class="tile-hint mt-2">Low bars where nothing moved are normal. Only frames dropped by capture, or a slow game, make a clip choppy.</p>
      </template>
      <button
        v-else
        type="button"
        :disabled="measuring || !stats"
        class="gr-fill-muted flex h-10 w-full items-center justify-center gap-2 rounded-xl text-xs font-bold transition-all active:scale-[0.99] disabled:opacity-60"
        @click="measure"
      >
        <AppIcon name="activity" :size="15" :stroke="2.3" :class="{ 'animate-pulse': measuring }" />
        {{ measuring ? 'Checking every frame…' : 'Check smoothness' }}
      </button>
    </section>

    <!-- What's capturing right now -->
    <section v-if="captures.length">
      <p class="gr-label mb-2">Live capture</p>
      <div class="space-y-2">
        <div v-for="c in captures" :key="c.kind" class="tile flex flex-wrap items-center gap-x-5 gap-y-2">
          <div class="min-w-0 flex-1">
            <p class="tile-label">{{ c.kind }}</p>
            <p class="truncate text-sm font-black">{{ c.stats.source }}</p>
            <p v-if="c.stats.format" class="tile-hint">
              {{ c.stats.format.captureWidth }}×{{ c.stats.format.captureHeight }}
              <template v-if="c.stats.format.width !== c.stats.format.captureWidth">→ {{ c.stats.format.width }}×{{ c.stats.format.height }}</template>
              · {{ formatBitrate(c.stats.format.bitrateKbps) }} · {{ c.stats.encoder }}
            </p>
          </div>
          <div class="text-right">
            <p class="tile-label">From game</p>
            <p class="tile-value tabular-nums">{{ c.stats.deliveredFps.toFixed(0) }} fps</p>
          </div>
          <div class="text-right">
            <p class="tile-label">Saved</p>
            <p class="tile-value tabular-nums" :class="toneClass(captureTone(c.stats))">
              {{ c.stats.encodedFps.toFixed(0) }}<span class="text-stone-500">/{{ c.stats.format?.fps ?? 60 }}</span> fps
            </p>
          </div>
          <p
            v-if="c.stats.format && c.stats.deliveredFps > 0 && c.stats.deliveredFps < c.stats.format.fps * 0.95"
            class="tile-hint basis-full"
          >
            The game is drawing about {{ c.stats.deliveredFps.toFixed(0) }} fps right now, so the clip can't be smoother than that. Unfocused or minimized games often slow down.
          </p>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
@reference "../style.css";

.tile {
  @apply rounded-xl border border-white/[0.06] bg-white/[0.03] px-3 py-2;
}
.tile-label {
  @apply text-[10px] font-bold tracking-wider text-stone-500 uppercase;
}
.tile-value {
  @apply mt-0.5 text-sm font-black tabular-nums;
}
.tile-hint {
  @apply text-[11px] text-stone-500;
}
</style>
