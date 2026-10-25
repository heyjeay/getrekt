<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import AppIcon, { type IconName } from './icons/AppIcon.vue'
import { isSelected, targetFor, useCapture, type Source } from '@/composables/useCapture'
import { useSettings, type SystemAudio } from '@/composables/useSettings'
import { useRecorder } from '@/composables/useRecorder'
import { useNotch } from '@/composables/useNotch'
import { useVoice } from '@/composables/useVoice'
import { useRecordingSwitch } from '@/composables/useRecordingSwitch'
import ReclipIcon from './icons/ReclipIcon.vue'

const capture = useCapture()
const { detected, scanning, label, displays, games, windows } = capture
const { settings, save } = useSettings()
const { isActive } = useRecorder()
const { notify } = useNotch()

const open = ref(false)
const root = ref<HTMLElement>()

const audioModes: { value: SystemAudio; label: string }[] = [
  { value: 'app', label: 'This app' },
  { value: 'all', label: 'Everything' },
  { value: 'off', label: 'Off' },
]

const voice = useVoice()
const { allowed, setAllowed, keyLabel, watch: watchSwitch } = useRecordingSwitch()

function toggle() {
  open.value = !open.value
  if (open.value) capture.scan()
}

async function update(patch: Parameters<typeof save>[0]) {
  try {
    await save(patch)
  } catch (error) {
    notify({ title: "Couldn't save", detail: String(error), tone: 'bad', icon: 'close' })
  }
}

function choose(source: Source | 'auto') {
  update({ target: source === 'auto' ? { mode: 'auto' } : targetFor(source) })
}

function onPointerDown(event: PointerEvent) {
  if (open.value && !root.value?.contains(event.target as Node)) open.value = false
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') open.value = false
}

onMounted(() => {
  // Detect once so the button can say "Fortnite" instead of "Auto detect" right away.
  capture.scan()
  // The header is always mounted, so this is where the switch's notch message gets its listener.
  watchSwitch()
  voice.load()
  document.addEventListener('pointerdown', onPointerDown)
  document.addEventListener('keydown', onKey)
})

onUnmounted(() => {
  document.removeEventListener('pointerdown', onPointerDown)
  document.removeEventListener('keydown', onKey)
})

const icon = (s: Source): IconName => (s.kind === 'display' ? 'monitor' : s.isGame ? 'gamepad' : 'window')
</script>

<template>
  <div ref="root" class="relative">
    <button
      type="button"
      :disabled="isActive"
      title="What to record"
      :aria-label="`Record: ${label}`"
      class="group gr-fill-muted flex h-9 w-9 max-w-[240px] items-center justify-center gap-2 rounded-xl text-[13px] font-semibold transition-all outline-none focus-visible:ring-2 focus-visible:ring-[rgb(var(--accent-tint-rgb)/0.6)] active:scale-95 disabled:opacity-50 sm:h-11 sm:w-11 sm:rounded-[14px] md:w-auto md:pr-2.5 md:pl-3"
      :class="{ '!border-[rgb(var(--accent-rgb)/0.35)]': open }"
      @click="toggle"
    >
      <AppIcon
        :name="settings.target.mode === 'auto' ? 'sparkle' : settings.target.mode === 'display' ? 'monitor' : 'window'"
        :size="16"
        class="shrink-0 text-white/70"
      />
      <!-- Label and extras only once there's room; narrow windows get an icon button. -->
      <span class="hidden truncate md:inline">{{ label }}</span>
      <!-- What's being heard, revealed on hover (or while the menu is open) to keep the header calm. -->
      <span v-if="settings.systemAudio !== 'off' || settings.microphone" class="extras" :class="{ 'extras-shown': open }">
        <AppIcon v-if="settings.systemAudio !== 'off'" name="volume" :size="15" class="shrink-0" />
        <AppIcon v-if="settings.microphone" name="mic" :size="15" class="shrink-0" />
      </span>
      <AppIcon name="chevron" :size="15" class="hidden shrink-0 text-white/50 transition md:block" :class="{ 'rotate-180': open }" />
    </button>

    <!-- Below md the menu is a full-width sheet under the header; the picker sits too far in to anchor it. -->
    <Transition name="pop">
      <div
        v-if="open"
        class="gr-surface z-50 flex flex-col max-md:fixed max-md:inset-x-3 max-md:top-[70px] max-md:max-h-[calc(100vh-82px)] md:absolute md:top-[calc(100%+10px)] md:right-0 md:max-h-[min(640px,calc(100vh-100px))] md:w-[360px] overflow-hidden rounded-2xl !bg-[rgb(var(--surface-2-rgb))] shadow-[0_16px_48px_-12px_rgba(0,0,0,0.85)]"
      >
        <div class="flex items-center justify-between px-5 pt-4 pb-2">
          <h2 class="gr-label">Record</h2>
          <button
            type="button"
            title="Rescan"
            class="grid size-7 place-items-center rounded-full text-white/50 hover:bg-white/10 hover:text-white"
            @click="capture.scan()"
          >
            <AppIcon name="refresh" :size="14" :class="{ 'animate-spin': scanning }" />
          </button>
        </div>

        <div class="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
          <!-- Above the sources, because it decides whether any of them matter. -->
          <label
            class="mb-1.5 flex cursor-pointer items-center gap-3 rounded-xl px-3 py-2.5 text-sm transition"
            :class="allowed ? 'hover:bg-white/5' : 'bg-amber-500/10'"
            :title="`Stops recording and the Reclip buffer. ${keyLabel} does this from anywhere.`"
          >
            <AppIcon :name="allowed ? 'record' : 'stop'" :size="16" :class="allowed ? 'text-white/60' : 'text-amber-300'" />
            <span class="min-w-0 flex-1">
              <span class="block" :class="allowed ? '' : 'font-bold text-amber-200'">
                {{ allowed ? 'Recording allowed' : 'Recording is off' }}
              </span>
              <span class="block truncate text-xs" :class="allowed ? 'text-white/50' : 'text-amber-200/70'">
                {{ allowed ? `Off also stops the Reclip buffer · ${keyLabel}` : `Nothing is being captured · ${keyLabel}` }}
              </span>
            </span>
            <input
              type="checkbox"
              class="peer sr-only"
              :checked="allowed"
              @change="setAllowed(($event.target as HTMLInputElement).checked)"
            />
            <span class="switch" />
          </label>

          <button
            type="button"
            class="option"
            :class="{ selected: settings.target.mode === 'auto' }"
            @click="choose('auto')"
          >
            <span class="icon bg-gradient-to-br from-brand-orange to-brand-red text-white"><AppIcon name="sparkle" :size="16" /></span>
            <span class="min-w-0 flex-1">
              <span class="block">Auto detect game</span>
              <span class="block truncate text-xs text-white/50">
                {{ detected ? `Found ${detected.title}` : 'No game running, records your main display' }}
              </span>
            </span>
          </button>

          <template v-for="group in [
            { title: 'Games', items: games },
            { title: 'Displays', items: displays },
            { title: 'Windows', items: windows },
          ]" :key="group.title">
            <template v-if="group.items.length">
              <p class="px-3 pt-3 pb-1 text-[11px] font-semibold tracking-wider text-white/35 uppercase">{{ group.title }}</p>
              <button
                v-for="source in group.items"
                :key="`${source.kind}-${source.process}-${source.title}`"
                type="button"
                class="option"
                :class="{ selected: isSelected(source, settings.target) }"
                @click="choose(source)"
              >
                <span class="icon" :class="source.isGame ? 'bg-go/15 text-go' : 'bg-white/5 text-white/70'">
                  <AppIcon :name="icon(source)" :size="16" />
                </span>
                <span class="min-w-0 flex-1">
                  <span class="block truncate">{{ source.title }}</span>
                  <span class="block truncate text-xs text-white/45">
                    <template v-if="source.kind === 'display'">
                      {{ source.width }}×{{ source.height }}{{ source.primary ? ' · Primary' : '' }}
                    </template>
                    <template v-else>{{ source.process }}{{ source.minimized ? ' · minimized' : '' }}</template>
                  </span>
                </span>
              </button>
            </template>
          </template>
        </div>

        <div class="border-t border-white/5 px-5 pt-3 pb-4">
          <h2 class="gr-label mb-2.5">Audio</h2>
          <div class="mb-3 grid grid-cols-3 gap-1 rounded-lg bg-white/5 p-1 text-xs">
            <button
              v-for="mode in audioModes"
              :key="mode.value"
              type="button"
              class="rounded-md py-1.5 transition"
              :class="settings.systemAudio === mode.value ? 'gr-fill-soft text-white' : 'text-white/60 hover:text-white'"
              :title="mode.value === 'app' ? 'Only the app you’re recording. Discord, music and other tabs are left out.' : mode.value === 'all' ? 'Everything you hear, including Discord and music' : undefined"
              @click="update({ systemAudio: mode.value })"
            >
              {{ mode.label }}
            </button>
          </div>
          <!-- A whole display has no single app to isolate, so say what actually happens. -->
          <p v-if="settings.systemAudio === 'app' && settings.target.mode === 'display'" class="-mt-1 mb-3 text-[11px] text-stone-500">
            Recording a whole display, so all audio is captured. Pick a game or window to keep other apps out.
          </p>
          <label class="flex cursor-pointer items-center gap-3 text-sm">
            <AppIcon name="mic" :size="16" class="text-white/60" />
            <span class="flex-1">Microphone</span>
            <input
              type="checkbox"
              class="peer sr-only"
              :checked="settings.microphone"
              @change="update({ microphone: ($event.target as HTMLInputElement).checked })"
            />
            <span class="switch" />
          </label>
          <label class="mt-3 flex cursor-pointer items-center gap-3 text-sm" title="Say “clip that” to Reclip hands-free. Set where it posts in Settings → Social.">
            <ReclipIcon :size="16" />
            <span class="min-w-0 flex-1">
              Say “clip that”
              <span v-if="voice.downloading.value !== null" class="block text-[11px] text-stone-500">Getting the voice model · {{ voice.downloading.value }}%</span>
              <span v-else-if="voice.error.value" class="block truncate text-[11px] text-rose-300">{{ voice.error.value }}</span>
            </span>
            <input
              type="checkbox"
              class="peer sr-only"
              :checked="settings.voiceClip"
              :disabled="voice.downloading.value !== null"
              @change="voice.setEnabled(($event.target as HTMLInputElement).checked)"
            />
            <span class="switch" />
          </label>
          <label class="mt-3 flex cursor-pointer items-center gap-3 text-sm" title="Post every Reclip to the places picked in Settings → Social, after a 5-second countdown.">
            <AppIcon name="send" :size="16" class="text-white/60" />
            <span class="min-w-0 flex-1">Auto-post Reclips</span>
            <input
              type="checkbox"
              class="peer sr-only"
              :checked="settings.autoPost"
              @change="update({ autoPost: ($event.target as HTMLInputElement).checked })"
            />
            <span class="switch" />
          </label>
        </div>
      </div>
    </Transition>
  </div>
</template>

<style scoped>
@reference '../style.css';

.extras {
  @apply -ml-2 hidden max-w-0 shrink-0 items-center gap-2 overflow-hidden text-white/50 opacity-0 transition-all duration-200 ease-out xl:flex;
}
.group:hover .extras,
.group:focus-visible .extras,
.extras-shown {
  @apply ml-0 max-w-12 opacity-100;
}
.switch {
  @apply relative h-5 w-9 shrink-0 rounded-full bg-white/15 transition peer-checked:bg-[rgb(var(--accent-rgb))] peer-focus-visible:ring-2 peer-focus-visible:ring-white/60 after:absolute after:top-0.5 after:left-0.5 after:size-4 after:rounded-full after:bg-white after:transition peer-checked:after:translate-x-4;
}
.option {
  @apply flex w-full items-center gap-3 rounded-xl px-3 py-2 text-left text-sm transition hover:bg-white/5;
}
.option.selected {
  background: rgb(var(--accent-rgb) / 0.14);
}
.icon {
  @apply grid size-8 shrink-0 place-items-center rounded-lg;
}
.pop-enter-active,
.pop-leave-active {
  transition:
    opacity 140ms ease,
    transform 160ms cubic-bezier(0.2, 0.8, 0.2, 1);
}
.pop-enter-from,
.pop-leave-to {
  opacity: 0;
  transform: translateY(-6px) scale(0.98);
}
</style>
