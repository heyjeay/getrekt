<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import AppIcon, { type IconName } from '@/components/icons/AppIcon.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import HotkeyInput from '@/components/HotkeyInput.vue'
import { defaultHotkeys, useSettings, type AppSettings, type Hotkeys } from '@/composables/useSettings'
import { useLibrary } from '@/composables/useLibrary'
import { useNotch } from '@/composables/useNotch'

const { settings, load, save } = useSettings()
const library = useLibrary()
const { notify } = useNotch()

interface OutputDevice {
  id: string
  name: string
  isDefault: boolean
  isVirtual: boolean
}

const defaultDir = ref('')
const outputs = ref<OutputDevice[]>([])
const hotkeyError = ref('')
const folderError = ref('')

const saveDir = computed(() => settings.value.outputDir ?? defaultDir.value)

async function update(patch: Partial<AppSettings>) {
  try {
    await save(patch)
  } catch (error) {
    notify({ title: "Couldn't save setting", detail: String(error), tone: 'bad', icon: 'close' })
  }
}

async function setHotkey(which: keyof Hotkeys, value: string) {
  hotkeyError.value = ''
  try {
    await save({ hotkeys: { ...settings.value.hotkeys, [which]: value } })
  } catch (error) {
    // The backend restored the previous keys; say why the new one didn't stick.
    hotkeyError.value = String(error)
  }
}

async function resetHotkeys() {
  hotkeyError.value = ''
  try {
    await save({ hotkeys: { ...defaultHotkeys } })
  } catch (error) {
    hotkeyError.value = String(error)
  }
}

async function chooseFolder() {
  folderError.value = ''
  const picked = await open({ directory: true, title: 'Save clips to…', defaultPath: saveDir.value || undefined })
  if (typeof picked !== 'string') return
  try {
    await save({ outputDir: picked })
    library.refresh()
  } catch (error) {
    folderError.value = String(error)
  }
}

async function resetFolder() {
  folderError.value = ''
  await update({ outputDir: null })
  library.refresh()
}

const fpsOptions = [
  { value: 30 as const, label: '30 fps', hint: 'Smaller files' },
  { value: 60 as const, label: '60 fps', hint: 'Smoother motion' },
]
const qualityOptions = [
  { value: 'low' as const, label: 'Low', hint: 'About half the file size' },
  { value: 'medium' as const, label: 'Medium' },
  { value: 'high' as const, label: 'High', hint: 'Sharper fast motion, bigger files' },
]
const audioOptions = [
  { value: 'all' as const, label: 'Everything', hint: 'Game, Discord, music: everything you hear' },
  { value: 'app' as const, label: 'Game only', hint: 'Only the recorded app' },
  { value: 'off' as const, label: 'Off' },
]

const sections: { id: string; title: string; icon: IconName }[] = [
  { id: 'recording', title: 'Recording', icon: 'record' },
  { id: 'audio', title: 'Audio', icon: 'volume' },
  { id: 'hotkeys', title: 'Hotkeys', icon: 'keyboard' },
  { id: 'storage', title: 'Storage', icon: 'folder' },
  { id: 'interface', title: 'Interface', icon: 'sparkle' },
]

onMounted(async () => {
  load()
  defaultDir.value = await invoke<string>('default_recordings_dir').catch(() => '')
  outputs.value = await invoke<OutputDevice[]>('list_audio_outputs').catch(() => [])
})
</script>

<template>
  <div class="h-full overflow-y-auto">
    <div class="mx-auto max-w-3xl px-3 py-5 sm:px-6 sm:py-8">
      <header class="mb-5 px-1 sm:mb-8">
        <p class="gr-label mb-1.5">Preferences</p>
        <h1 class="text-3xl font-black tracking-tight">Settings</h1>
      </header>

      <div class="space-y-5">
        <!-- Recording -->
        <section class="gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon :name="sections[0].icon" :size="15" /> {{ sections[0].title }}</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Frame rate</p>
              <p class="row-hint">60 fps for games, 30 fps if you want smaller clips.</p>
            </div>
            <SegmentedControl label="Frame rate" :options="fpsOptions" :model-value="settings.fps" @update:model-value="update({ fps: $event })" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Quality</p>
              <p class="row-hint">Sets the bitrate. Clips are always H.264 so they play anywhere.</p>
            </div>
            <SegmentedControl label="Quality" :options="qualityOptions" :model-value="settings.quality" @update:model-value="update({ quality: $event })" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Show cursor</p>
              <p class="row-hint">Include the mouse pointer in recordings.</p>
            </div>
            <ToggleSwitch label="Show cursor" :model-value="settings.showCursor" @update:model-value="update({ showCursor: $event })" />
          </div>
        </section>

        <!-- Audio -->
        <section class="gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon :name="sections[1].icon" :size="15" /> {{ sections[1].title }}</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">System audio</p>
              <p class="row-hint">Game only leaves out Discord and music. Recording a whole display always captures everything.</p>
            </div>
            <SegmentedControl label="System audio" :options="audioOptions" :model-value="settings.systemAudio" @update:model-value="update({ systemAudio: $event })" />
          </div>

          <div class="row" :class="{ 'opacity-50': settings.systemAudio === 'off' }">
            <div class="row-text">
              <p class="row-title">Capture from</p>
              <p class="row-hint">
                Automatic skips virtual mixers like SteelSeries Sonar and Voicemeeter and records the device you actually
                hear.
              </p>
            </div>
            <select
              aria-label="Audio output to capture"
              class="gr-fill-muted h-10 max-w-[260px] shrink-0 rounded-xl px-3 text-xs font-bold outline-none"
              :disabled="settings.systemAudio === 'off'"
              :value="settings.audioOutput ?? ''"
              @change="update({ audioOutput: ($event.target as HTMLSelectElement).value || null })"
            >
              <option value="" class="bg-stone-900">Automatic</option>
              <option v-for="device in outputs" :key="device.id" :value="device.id" class="bg-stone-900">
                {{ device.name }}{{ device.isDefault ? ' (default)' : '' }}
              </option>
            </select>
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Microphone</p>
              <p class="row-hint">Mix your default mic into the clip.</p>
            </div>
            <ToggleSwitch label="Microphone" :model-value="settings.microphone" @update:model-value="update({ microphone: $event })" />
          </div>
        </section>

        <!-- Hotkeys -->
        <section class="gr-card rounded-3xl p-4 sm:p-6">
          <div class="flex items-center justify-between">
            <h2 class="section-title !mb-0"><AppIcon :name="sections[2].icon" :size="15" /> {{ sections[2].title }}</h2>
            <button type="button" class="text-xs font-bold text-stone-400 transition hover:text-white" @click="resetHotkeys">
              Reset to F4
            </button>
          </div>
          <p class="mt-1 mb-2 text-xs text-stone-500">Work everywhere, even in fullscreen games. Click a key to change it.</p>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Start / stop recording</p>
            </div>
            <HotkeyInput label="Start or stop recording" :model-value="settings.hotkeys.record" @update:model-value="setHotkey('record', $event)" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Pause / resume</p>
            </div>
            <HotkeyInput label="Pause or resume" :model-value="settings.hotkeys.pause" @update:model-value="setHotkey('pause', $event)" />
          </div>

          <p v-if="hotkeyError" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-4 py-2.5 text-sm text-rose-300">{{ hotkeyError }}</p>
        </section>

        <!-- Storage -->
        <section class="gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon :name="sections[3].icon" :size="15" /> {{ sections[3].title }}</h2>

          <div class="row">
            <div class="row-text min-w-0">
              <p class="row-title">Save clips to</p>
              <p class="row-hint truncate select-text" :title="saveDir">{{ saveDir || '…' }}</p>
            </div>
            <div class="flex shrink-0 gap-2">
              <button type="button" class="btn-muted gr-fill-muted" @click="invoke('open_recordings_dir')">Open</button>
              <button v-if="settings.outputDir" type="button" class="btn-muted gr-fill-muted" @click="resetFolder">Reset</button>
              <button type="button" class="btn-muted gr-fill-muted" @click="chooseFolder">Change…</button>
            </div>
          </div>
          <p v-if="folderError" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-4 py-2.5 text-sm text-rose-300">{{ folderError }}</p>
        </section>

        <!-- Interface -->
        <section class="gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon :name="sections[4].icon" :size="15" /> {{ sections[4].title }}</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Recording island</p>
              <p class="row-hint">The timer pill at the top of the screen. It never shows up in your clips.</p>
            </div>
            <ToggleSwitch label="Recording island" :model-value="settings.showIsland" @update:model-value="update({ showIsland: $event })" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Sound effects</p>
              <p class="row-hint">Chime when recording starts, pauses and saves. The start chime is kept out of your clips.</p>
            </div>
            <ToggleSwitch label="Sound effects" :model-value="settings.soundEffects" @update:model-value="update({ soundEffects: $event })" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Minimize when recording starts</p>
              <p class="row-hint">Hide GetRekt when you press Record inside the app.</p>
            </div>
            <ToggleSwitch
              label="Minimize when recording starts"
              :model-value="settings.minimizeOnRecord"
              @update:model-value="update({ minimizeOnRecord: $event })"
            />
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.section-title {
  @apply mb-2 flex items-center gap-2 text-sm font-black tracking-wide text-[rgb(var(--accent-tint-rgb))] uppercase;
}
.row {
  @apply flex flex-col items-stretch gap-3 border-t border-white/[0.05] py-4 first-of-type:border-t-0 sm:flex-row sm:items-center sm:justify-between sm:gap-6;
}
/* Switches stay small and right-aligned even when a row stacks. */
.row > :deep(button[role='switch']) {
  @apply self-end sm:self-auto;
}
.row-text {
  @apply min-w-0 flex-1;
}
.row-title {
  @apply text-[15px] font-semibold;
}
.row-hint {
  @apply mt-0.5 text-xs text-stone-400;
}
.btn-muted {
  @apply h-9 rounded-xl px-3.5 text-xs font-bold transition-all active:scale-95;
}
</style>
