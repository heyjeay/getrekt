<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import AppIcon from './icons/AppIcon.vue'
import HotkeyInput from './HotkeyInput.vue'
import SegmentedControl from './SegmentedControl.vue'
import ToggleSwitch from './ToggleSwitch.vue'
import AdminNotice from './AdminNotice.vue'
import { defaultHotkeys, useSettings, type Hotkeys } from '@/composables/useSettings'
import { useNotch } from '@/composables/useNotch'

/** Screenshots: the keys, where they're saved, and Windows 11 keeping Print Screen to itself. */
const { settings, save } = useSettings()
const { notify } = useNotch()

const folder = ref('')
const printScreenTaken = ref(false)
const error = ref('')
const busy = ref(false)

const keys: { which: keyof Hotkeys; title: string; hint: string }[] = [
  { which: 'shot', title: 'Screenshot', hint: 'Takes whatever the setting above says.' },
  { which: 'shotRegion', title: 'Screenshot an area', hint: 'Freezes the screen so you can drag out the part you want.' },
  { which: 'shotScreen', title: 'Screenshot the screen', hint: 'The whole screen your mouse is on.' },
]

async function refresh() {
  folder.value = await invoke<string>('screenshot_folder').catch(() => '')
  printScreenTaken.value = await invoke<boolean>('print_screen_taken').catch(() => false)
}

async function setKey(which: keyof Hotkeys, value: string) {
  error.value = ''
  try {
    await save({ hotkeys: { ...settings.value.hotkeys, [which]: value } })
  } catch (e) {
    error.value = String(e)
  }
}

async function setTakeOver(on: boolean) {
  await save({ takePrintScreen: on })
  await refresh()
}

async function takeBack() {
  busy.value = true
  try {
    await invoke('release_print_screen')
    notify({ title: 'Print Screen is yours', detail: 'GetRekt takes the shot now', icon: 'check' })
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
    await refresh()
  }
}

async function pickFolder() {
  const picked = await open({ directory: true, defaultPath: folder.value || undefined })
  if (typeof picked === 'string') {
    await save({ screenshotDir: picked })
    await refresh()
  }
}

async function useDefault() {
  await save({ screenshotDir: null })
  await refresh()
}

async function test(kind: 'source' | 'region') {
  error.value = ''
  try {
    await invoke('take_screenshot', { kind })
  } catch (e) {
    error.value = String(e)
  }
}

onMounted(refresh)
</script>

<template>
  <section class="gr-card rounded-3xl p-4 sm:p-6">
    <h2 class="section-title"><AppIcon name="image" :size="15" /> Screenshots</h2>
    <p class="mb-2 text-xs text-stone-500">
      Saved as PNGs and copied, ready to paste into Discord. Taken the same way GetRekt records, so fullscreen games come out properly
      instead of black.
    </p>

    <AdminNotice />

    <!-- Windows 11 opens its Snipping Tool on Print Screen and never passes the key on, so GetRekt
         takes the key for itself. The toggle hands it back. -->
    <div class="row">
      <div class="row-text">
        <p class="row-title">Use the Print Screen key</p>
        <p class="row-hint">
          Windows normally opens its own Snipping Tool with this key. GetRekt takes it so your screenshot keys work.
          <template v-if="settings.takePrintScreen && printScreenTaken"> Windows still has it — try again below.</template>
        </p>
      </div>
      <ToggleSwitch
        label="Use the Print Screen key"
        :model-value="settings.takePrintScreen"
        @update:model-value="setTakeOver($event)"
      />
    </div>

    <div v-if="settings.takePrintScreen && printScreenTaken" class="mb-3 flex flex-wrap items-center gap-3 rounded-2xl bg-paused/10 p-3">
      <AppIcon name="keyboard" :size="16" class="shrink-0 text-paused" />
      <p class="min-w-0 flex-1 text-xs leading-5 text-stone-300">Windows is still holding Print Screen.</p>
      <button type="button" class="gr-fill-soft gr-shine h-9 shrink-0 rounded-xl px-4 text-xs font-bold" :disabled="busy" @click="takeBack">
        Try again
      </button>
    </div>

    <div class="row">
      <div class="row-text">
        <p class="row-title">Print Screen takes</p>
        <p class="row-hint">
          What the plain screenshot key captures. The other two keys always do their own thing: an area, or the whole screen.
        </p>
      </div>
      <SegmentedControl
        label="What Print Screen takes"
        :options="[
          { value: 'window' as const, label: 'The window', hint: 'The game or app in front' },
          { value: 'source' as const, label: 'What you record', hint: 'The recording source' },
          { value: 'screen' as const, label: 'Whole screen', hint: 'The screen your mouse is on' },
        ]"
        :model-value="settings.screenshotTarget"
        @update:model-value="save({ screenshotTarget: $event })"
      />
    </div>

    <div v-for="key in keys" :key="key.which" class="row">
      <div class="row-text">
        <p class="row-title">{{ key.title }}</p>
        <p class="row-hint">{{ key.hint }}</p>
      </div>
      <HotkeyInput :label="key.title" :model-value="settings.hotkeys[key.which]" @update:model-value="setKey(key.which, $event)" />
    </div>

    <div class="row">
      <div class="row-text">
        <p class="row-title">A folder for each app</p>
        <p class="row-hint">
          Shots go into a folder named after the game or app, like Pictures\GetRekt\TheFinals. Off puts them all together; either way the
          app's name is in the file name and you can filter by it in Media.
        </p>
      </div>
      <ToggleSwitch
        label="A folder for each app"
        :model-value="settings.screenshotAppFolders"
        @update:model-value="save({ screenshotAppFolders: $event })"
      />
    </div>

    <div class="row">
      <div class="row-text">
        <p class="row-title">Handle HDR screens</p>
        <p class="row-hint">
          On an HDR screen Windows hands over brighter-than-white pictures, which come out washed out unless they're brought back into
          range. Turn this off if your shots look better without it.
        </p>
      </div>
      <ToggleSwitch label="Handle HDR screens" :model-value="settings.screenshotHdr" @update:model-value="save({ screenshotHdr: $event })" />
    </div>

    <div class="row">
      <div class="row-text">
        <p class="row-title">Copy to the clipboard</p>
        <p class="row-hint">Every screenshot is ready to paste the moment you take it.</p>
      </div>
      <ToggleSwitch
        label="Copy screenshots to the clipboard"
        :model-value="settings.screenshotCopy"
        @update:model-value="save({ screenshotCopy: $event })"
      />
    </div>

    <div class="row !items-stretch sm:!items-center">
      <div class="row-text">
        <p class="row-title">Saved to</p>
        <p class="row-hint truncate font-mono select-text" :title="folder">{{ folder || 'Pictures\\GetRekt' }}</p>
      </div>
      <div class="flex shrink-0 gap-2">
        <button
          v-if="settings.screenshotDir"
          type="button"
          class="text-[11px] font-bold text-stone-500 transition hover:text-white"
          @click="useDefault"
        >
          Reset
        </button>
        <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="pickFolder">Change…</button>
        <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="invoke('open_screenshot_folder')">
          Open
        </button>
      </div>
    </div>

    <div class="mt-3 flex flex-wrap gap-2 border-t border-white/[0.05] pt-3">
      <button type="button" class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold" @click="test('source')">
        <AppIcon name="image" :size="13" class="mr-1 inline" />
        Take one now
      </button>
      <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="test('region')">Choose an area</button>
    </div>

    <p v-if="error" role="alert" class="mt-2 text-xs text-rose-300">{{ error }}</p>
  </section>
</template>

<style scoped>
@reference '../style.css';

.section-title {
  @apply mb-3 flex items-center gap-2 text-xs font-black tracking-[0.18em] text-[rgb(var(--accent-tint-rgb))] uppercase;
}

.row {
  @apply flex flex-wrap items-center gap-3 border-t border-white/[0.05] py-3 first-of-type:border-0;
}

.row-text {
  @apply min-w-0 flex-1;
}

.row-title {
  @apply text-[15px] font-semibold;
}

.row-hint {
  @apply text-[13px] text-stone-500;
}
</style>
