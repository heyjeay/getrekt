<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { recall, remember } from '@/composables/useRemembered'
import { useRoute, useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import AppIcon, { type IconName } from '@/components/icons/AppIcon.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import HotkeyInput from '@/components/HotkeyInput.vue'
import ScreenshotSettings from '@/components/ScreenshotSettings.vue'
import AdminNotice from '@/components/AdminNotice.vue'
import { useLock } from '@/composables/useLock'
import { useFriendRequests } from '@/composables/useFriendRequests'
import SharingSettings from '@/components/SharingSettings.vue'
import SocialSettings from '@/components/SocialSettings.vue'
import SelectMenu from '@/components/SelectMenu.vue'
import { defaultHotkeys, useSettings, type AppSettings, type Hotkeys } from '@/composables/useSettings'
import { useLibrary } from '@/composables/useLibrary'
import { useNotch } from '@/composables/useNotch'
import { formatBytes, formatSeconds, useReplay } from '@/composables/useReplay'
import ReclipIcon from '@/components/icons/ReclipIcon.vue'
import { useUpdates } from '@/composables/useUpdates'
import { useDownloads } from '@/composables/useDownloads'
import StorageBar from '@/components/StorageBar.vue'
import { formatSize, useStorage } from '@/composables/useStorage'

const { settings, load, save } = useSettings()
const library = useLibrary()
const { notify } = useNotch()
const { status: replay, load: loadReplay } = useReplay()

const replayLengths = [15, 30, 60, 120, 300].map((value) => ({ value, label: formatSeconds(value) }))

/** Disk the buffer will settle at, from what it's actually writing (resolution and quality vary). */
const replayDisk = computed(() => {
  const r = replay.value
  if (!r?.running || r.bufferedMs < 4000 || !r.diskBytes) return null
  const perSecond = r.diskBytes / (r.bufferedMs / 1000)
  // One extra segment is kept so a saved clip is never short.
  return formatBytes(perSecond * (settings.value.replaySeconds + 5))
})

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
  { value: 'app' as const, label: 'This app', hint: 'Only the game or window you’re recording' },
  { value: 'all' as const, label: 'Everything', hint: 'Game, Discord, music: everything you hear' },
  { value: 'off' as const, label: 'Off' },
]

// --- Sidebar and search ------------------------------------------------------------------------

interface Section {
  id: string
  title: string
  /** Reclip has its own icon component. */
  icon: IconName | null
  /** Extra words search should find the section by, beyond what's written in it. */
  keywords: string
}

const sections: Section[] = [
  { id: 'replay', title: 'Reclip', icon: null, keywords: 'instant replay buffer length save background' },
  { id: 'recording', title: 'Recording', icon: 'record', keywords: 'video fps frame rate quality bitrate cursor mouse' },
  { id: 'audio', title: 'Audio', icon: 'volume', keywords: 'sound system audio microphone mic output device speakers' },
  { id: 'hotkeys', title: 'Hotkeys', icon: 'keyboard', keywords: 'keys shortcuts keyboard bind' },
  { id: 'shots', title: 'Screenshots', icon: 'image', keywords: 'screenshot print screen prtsc capture image png clipboard area region snip' },
  { id: 'social', title: 'Social', icon: 'send', keywords: 'discord post webhook channel voice command clip that mic tiktok youtube shorts reels' },
  { id: 'sharing', title: 'Sharing', icon: 'users', keywords: 'friends feed peer' },
  { id: 'storage', title: 'Storage', icon: 'folder', keywords: 'folder disk space location leftover files recycle' },
  { id: 'locked', title: 'Locked folders', icon: 'folder', keywords: 'lock locked hide hidden code pin private secret password folder' },
  { id: 'general', title: 'General', icon: 'sliders', keywords: 'island sound effects startup windows boot tray discord status rich presence rpc minimize scrolling' },
  { id: 'updates', title: 'Updates', icon: 'refresh', keywords: 'version about download install' },
  { id: 'support', title: 'Support', icon: 'comment', keywords: 'help logs log bug report problem crash export discord' },
]
const sectionIds = new Set(sections.map((s) => s.id))

/** The name friends add you by, and the code that moves it to another PC. */
const names = useFriendRequests()
const showCode = ref(false)
const movingName = ref('')
const movingCode = ref('')
const nameError = ref('')
const nameBusy = ref(false)
const codeCopied = ref(false)

async function copyName() {
  await navigator.clipboard.writeText(names.myHandle.value).catch(() => {})
}

async function copyCode() {
  await navigator.clipboard.writeText(names.recovery.value).catch(() => {})
  codeCopied.value = true
  window.setTimeout(() => (codeCopied.value = false), 1600)
}

async function moveName() {
  nameBusy.value = true
  nameError.value = ''
  try {
    await names.recoverName(movingName.value, movingCode.value)
    movingName.value = ''
    movingCode.value = ''
  } catch (e) {
    nameError.value = String(e)
  } finally {
    nameBusy.value = false
  }
}

onMounted(names.loadHandle)

/** Folders kept out of sight behind a code. */
const lock = useLock()
const codeNow = ref('')
const codeNext = ref('')
const lockError = ref('')
const lockBusy = ref(false)

async function saveCode() {
  lockBusy.value = true
  lockError.value = ''
  try {
    await lock.setCode(codeNow.value, codeNext.value)
    codeNow.value = ''
    codeNext.value = ''
  } catch (e) {
    lockError.value = String(e)
  } finally {
    lockBusy.value = false
  }
}

async function unlockFolder(folder: string) {
  lockError.value = ''
  lock.withCode(`Unlock ${folder}`, () => {
    lock.setLocked(folder, false).catch((e) => (lockError.value = String(e)))
  })
}

onMounted(lock.refresh)

const route = useRoute()
const router = useRouter()
const scroller = ref<HTMLElement>()
const content = ref<HTMLElement>()
const searchBox = ref<HTMLInputElement>()
const query = ref('')
/** Sections with a match while searching; null when not searching. */
const matches = ref<Set<string> | null>(null)

/**
 * The section in the URL (so deep links like "Turn on sharing" land on it), else the one that was
 * open last time, else Reclip.
 */
const active = computed(() => {
  const id = route.hash.slice(1)
  if (sectionIds.has(id)) return id
  const last = recall('settings.section', 'replay')
  return sectionIds.has(last) ? last : 'replay'
})

// Remembered as it changes, rather than on the way out, so a crash doesn't lose it.
watch(active, (id) => remember('settings.section', id), { immediate: true })

function shown(id: string) {
  return matches.value ? matches.value.has(id) : active.value === id
}

function go(id: string) {
  query.value = ''
  router.replace({ hash: `#${id}` })
  scroller.value?.scrollTo({ top: 0 })
}

/** Shows only the rows that match every word typed, across all sections. */
function applySearch() {
  const words = query.value.trim().toLowerCase().split(/\s+/).filter(Boolean)
  const hits = (text: string) => words.every((w) => text.toLowerCase().includes(w))
  const found = new Set<string>()
  for (const section of content.value?.querySelectorAll<HTMLElement>('[data-section]') ?? []) {
    const meta = sections.find((s) => s.id === section.dataset.section)
    if (!meta) continue
    const rows = [...section.querySelectorAll<HTMLElement>('.row')]
    const rowHits = rows.map((row) => words.length > 0 && hits(row.textContent ?? ''))
    // Typing a section's name shows all of it; its keywords only count when no row matched directly.
    const whole = words.length > 0 && (hits(meta.title) || (!rowHits.some(Boolean) && hits(meta.keywords)))
    rows.forEach((row, i) => (row.hidden = words.length > 0 && !rowHits[i] && !whole))
    let any = whole || rowHits.some(Boolean)
    // Sections built from their own components (Social, Sharing) match as a whole.
    if (words.length && !any && hits(section.textContent ?? '')) any = true
    if (any) found.add(meta.id)
  }
  matches.value = words.length ? found : null
}
watch(query, () => nextTick(applySearch))

/** In the narrow layout the sidebar is a row of chips; keep the current one on screen. */
function revealActive() {
  document.querySelector('.nav [aria-current="page"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}
watch(active, () => nextTick(revealActive))

/** Ctrl+F jumps to search, like a browser's settings page. */
function onKey(event: KeyboardEvent) {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
    event.preventDefault()
    searchBox.value?.focus()
    searchBox.value?.select()
  }
}
const updates = useUpdates()
const downloads = useDownloads()
const storage = useStorage()
const cleaning = ref(false)

const exportingLog = ref(false)
/** Where the last exported log was saved, shown so it can be found and sent. */
const exportedLog = ref<string | null>(null)
const logsFolder = ref<string | null>(null)

/** Saves a support log to the Desktop (Explorer opens on it) for sending to us. */
async function exportLog() {
  exportingLog.value = true
  try {
    exportedLog.value = await invoke<string>('export_logs')
    notify({ title: 'Log saved to your Desktop', detail: exportedLog.value.split(/[\\/]/).pop(), icon: 'check' })
  } catch (error) {
    notify({ title: 'Couldn’t save the log', detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    exportingLog.value = false
  }
}

async function copyText(text: string, what: string) {
  await navigator.clipboard.writeText(text)
  notify({ title: `${what} copied`, icon: 'check' }, 1800)
}

/** Videos left behind when a recording never finished; safe to bin. */
async function cleanLeftovers() {
  cleaning.value = true
  try {
    const freed = await storage.cleanLeftovers()
    notify({ title: `Freed ${formatSize(freed)}`, detail: 'Leftover files went to the Recycle Bin', icon: 'check' })
  } catch (error) {
    notify({ title: "Couldn't clean up", detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    cleaning.value = false
  }
}
const updateHint = computed(() => {
  const u = updates
  if (u.installing.value) return u.progress.value?.phase === 'installing' ? 'Installing, GetRekt will reopen…' : `Downloading update${u.percent.value === null ? '' : ` ${u.percent.value}%`}…`
  if (u.available.value) return `Version ${u.available.value.version} is ready to install.`
  if (u.checking.value) return 'Checking for updates…'
  if (u.error.value) return 'Couldn’t check for updates. Try again in a bit.'
  const time = (d: Date) => d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
  // The backend checks by itself every 30 minutes; say when, so "Check now" is optional.
  const next = u.nextCheck.value ? ` Next automatic check at ${time(u.nextCheck.value)}.` : ''
  if (u.error.value) return `Couldn’t check for updates.${next || ' Try again in a bit.'}`
  if (u.lastChecked.value) return `You’re up to date. Checked at ${time(u.lastChecked.value)}.${next}`
  return `Checks for updates automatically every 30 minutes.${next}`
})

onMounted(async () => {
  window.addEventListener('keydown', onKey)
  nextTick(revealActive)
  invoke<string | null>('logs_dir').then((dir) => (logsFolder.value = dir)).catch(() => {})
  load()
  loadReplay()
  downloads.load()
  storage.load(true)
  defaultDir.value = await invoke<string>('default_recordings_dir').catch(() => '')
  outputs.value = await invoke<OutputDevice[]>('list_audio_outputs').catch(() => [])
})
onUnmounted(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div ref="scroller" class="h-full overflow-y-auto">
    <div class="mx-auto flex max-w-5xl flex-col gap-4 px-3 py-5 sm:px-6 sm:py-8 md:flex-row md:gap-8">
      <aside class="md:sticky md:top-0 md:w-52 md:shrink-0 md:self-start">
        <header class="mb-4 px-1 md:mb-6">
          <p class="gr-label mb-1.5">Preferences</p>
          <h1 class="text-3xl font-black tracking-tight">Settings</h1>
        </header>

        <nav aria-label="Settings sections" class="nav">
          <button
            v-for="s in sections"
            :key="s.id"
            type="button"
            class="nav-item"
            :class="{ 'nav-active': !matches && active === s.id, 'nav-dim': matches && !matches.has(s.id) }"
            :aria-current="!matches && active === s.id ? 'page' : undefined"
            @click="go(s.id)"
          >
            <ReclipIcon v-if="!s.icon" :size="16" />
            <AppIcon v-else :name="s.icon" :size="16" />
            {{ s.title }}
          </button>
        </nav>

        <p v-if="updates.version.value" class="mt-6 hidden px-3 text-[11px] text-stone-600 md:block">GetRekt v{{ updates.version.value }}</p>
      </aside>

      <main ref="content" class="min-w-0 flex-1 md:max-w-3xl">
        <label class="search">
          <AppIcon name="search" :size="16" class="shrink-0 text-stone-500" />
          <input
            ref="searchBox"
            v-model="query"
            type="search"
            placeholder="Search settings"
            aria-label="Search settings"
            class="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-stone-500"
            @keydown.esc="query = ''"
          />
          <kbd v-if="!query" class="hidden rounded-md bg-white/[0.06] px-1.5 py-0.5 text-[10px] font-bold text-stone-500 sm:block">Ctrl F</kbd>
          <button v-else type="button" class="text-stone-400 hover:text-white" aria-label="Clear search" @click="query = ''">
            <AppIcon name="close" :size="14" />
          </button>
        </label>

        <p v-if="matches && !matches.size" class="px-1 py-10 text-center text-sm text-stone-500">No settings match “{{ query.trim() }}”.</p>

        <div class="space-y-5">
        <!-- Reclip (instant replay) -->
        <section v-show="shown('replay')" id="replay" data-section="replay" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><ReclipIcon :size="16" /> Reclip</h2>
          <p class="mb-2 text-xs text-stone-500">
            Keeps recording in the background so you can reclip what just happened. Nothing is kept until you press the hotkey.
          </p>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Reclip</p>
              <p class="row-hint">
                <template v-if="replay?.running">Buffering {{ replay.source }}.</template>
                <template v-else-if="replay?.error && settings.replayEnabled">Stopped: {{ replay.error }}</template>
                <template v-else>Uses your record source, audio and quality settings.</template>
              </p>
            </div>
            <ToggleSwitch label="Reclip" :model-value="settings.replayEnabled" @update:model-value="update({ replayEnabled: $event })" />
          </div>

          <div class="row" :class="{ 'opacity-50': !settings.replayEnabled }">
            <div class="row-text">
              <p class="row-title">Reclip length</p>
              <p class="row-hint">
                How much gets saved.
                <template v-if="replayDisk">Uses about {{ replayDisk }} of temporary disk space.</template>
              </p>
            </div>
            <SegmentedControl
              label="Reclip length"
              :options="replayLengths"
              :model-value="settings.replaySeconds"
              @update:model-value="update({ replaySeconds: $event })"
            />
          </div>

          <div class="row" :class="{ 'opacity-50': !settings.replayEnabled }">
            <div class="row-text">
              <p class="row-title">Save reclip</p>
              <p class="row-hint">Saves the last {{ formatSeconds(settings.replaySeconds) }} to Clips.</p>
            </div>
            <HotkeyInput label="Save reclip" :model-value="settings.hotkeys.replay" @update:model-value="setHotkey('replay', $event)" />
          </div>
        </section>

        <!-- Recording -->
        <section v-show="shown('recording')" id="recording" data-section="recording" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="record" :size="15" /> Recording</h2>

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
              <p class="row-title">Colour range</p>
              <p class="row-hint">
                Players on Windows all expect video in the 16-235 band and stretch it to fill the screen, so that's what GetRekt
                records. Full keeps every level untouched, which looks harsh in most players but suits an editor that handles the
                range itself.
              </p>
            </div>
            <SegmentedControl
              label="Colour range"
              :options="[
                { value: 'normal', label: 'Normal', hint: 'What players expect' },
                { value: 'full', label: 'Full', hint: 'For editing' },
              ]"
              :model-value="settings.clipFullRange ? 'full' : 'normal'"
              @update:model-value="update({ clipFullRange: $event === 'full' })"
            />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">A folder for each game</p>
              <p class="row-hint">
                Clips go into a folder named after the game, like Videos\GetRekt\TheFinals, the same way screenshots are filed. Off
                puts them all together. Clips you already have stay where they are either way.
              </p>
            </div>
            <ToggleSwitch
              label="A folder for each game"
              :model-value="settings.clipAppFolders"
              @update:model-value="update({ clipAppFolders: $event })"
            />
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
        <section v-show="shown('audio')" id="audio" data-section="audio" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="volume" :size="15" /> Audio</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">System audio</p>
              <p class="row-hint">This app records only the game or window you picked, so Discord, music and other tabs stay out. Recording a whole display always captures everything.</p>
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
            <SelectMenu
              label="Audio output to capture"
              class="w-full shrink-0 sm:w-[260px]"
              :disabled="settings.systemAudio === 'off'"
              :model-value="settings.audioOutput ?? ''"
              :options="[
                { value: '', label: 'Automatic' },
                ...outputs.map((d) => ({ value: d.id, label: d.name, hint: d.isDefault ? 'Default' : undefined })),
              ]"
              @update:model-value="update({ audioOutput: $event || null })"
            />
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
        <section v-show="shown('hotkeys')" id="hotkeys" data-section="hotkeys" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <div class="flex items-center justify-between">
            <h2 class="section-title !mb-0"><AppIcon name="keyboard" :size="15" /> Hotkeys</h2>
            <button type="button" class="text-xs font-bold text-stone-400 transition hover:text-white" @click="resetHotkeys">
              Reset to defaults
            </button>
          </div>
          <p class="mt-1 mb-2 text-xs text-stone-500">
            Work everywhere, even in fullscreen games. Click a key to change it.
          </p>

          <AdminNotice />

          <div class="row">
            <div class="row-text">
              <p class="row-title">Reclip</p>
            </div>
            <HotkeyInput label="Reclip" :model-value="settings.hotkeys.replay" @update:model-value="setHotkey('replay', $event)" />
          </div>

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

          <div class="row">
            <div class="row-text">
              <p class="row-title">Turn recording off / on</p>
              <p class="row-hint">
                The master switch. Off stops a recording in progress and the Reclip buffer with it, so nothing is being
                captured in the background either. Screenshots still work.
              </p>
            </div>
            <HotkeyInput
              label="Turn recording off or on"
              :model-value="settings.hotkeys.recordingSwitch"
              @update:model-value="setHotkey('recordingSwitch', $event)"
            />
          </div>

          <p v-if="hotkeyError" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-4 py-2.5 text-sm text-rose-300">{{ hotkeyError }}</p>
        </section>

        <div v-show="shown('shots')" id="shots" data-section="shots" class="pane"><ScreenshotSettings /></div>

        <SocialSettings v-show="shown('social')" id="social" data-section="social" class="pane" />

        <SharingSettings v-show="shown('sharing')" id="sharing" data-section="sharing" class="pane" />

        <!-- Storage -->
        <section v-show="shown('storage')" id="storage" data-section="storage" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="folder" :size="15" /> Storage</h2>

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

          <div class="row !block">
            <div class="mb-3 flex items-center justify-between gap-3">
              <p class="row-title">Space used</p>
              <button
                type="button"
                class="text-[11px] font-bold text-stone-400 transition hover:text-white disabled:opacity-50"
                :disabled="storage.loading.value"
                @click="storage.load(true)"
              >
                {{ storage.loading.value ? 'Checking…' : 'Refresh' }}
              </button>
            </div>
            <StorageBar />
          </div>

          <div v-if="storage.usage.value?.orphanCount" class="row">
            <div class="row-text">
              <p class="row-title">Leftover files</p>
              <p class="row-hint">
                {{ storage.usage.value.orphanCount }} unfinished recording{{ storage.usage.value.orphanCount === 1 ? '' : 's' }}
                taking {{ formatSize(storage.usage.value.orphanBytes) }}. They are left behind when GetRekt is closed mid-recording.
              </p>
            </div>
            <button type="button" class="btn-muted gr-fill-muted" :disabled="cleaning" @click="cleanLeftovers">
              {{ cleaning ? 'Cleaning…' : 'Move to Recycle Bin' }}
            </button>
          </div>
        </section>

        <!-- General -->
        <!-- The name friends add you by -->
        <section v-show="shown('sharing')" id="yourname" data-section="yourname" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="users" :size="15" /> Your name</h2>
          <p class="mb-3 text-xs text-stone-500">
            What friends type to add you. The first person to take a name gets #01, the next #02, and so on.
          </p>

          <div class="row">
            <div class="row-text">
              <p class="row-title">You're <span class="text-[rgb(var(--accent-tint-rgb))]">{{ names.myHandle.value || '…' }}</span></p>
              <p class="row-hint">Give this to a friend and they can send you a request from their GetRekt.</p>
            </div>
            <button
              type="button"
              class="gr-fill-muted h-9 shrink-0 rounded-xl px-4 text-xs font-bold"
              @click="copyName"
            >
              Copy
            </button>
          </div>

          <div class="row !items-stretch sm:!items-center">
            <div class="row-text">
              <p class="row-title">Recovery code</p>
              <p class="row-hint">
                Keep this somewhere safe. It's the only way to take your name with you to another PC — nothing is tied to an email,
                so if it's lost the name stays on this machine until it expires.
              </p>
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <code class="rounded-xl bg-black/40 px-3 py-2 font-mono text-xs tracking-wider select-all">
                {{ showCode ? names.recovery.value || 'none yet' : '••••-••••-••••-••••' }}
              </code>
              <button type="button" class="gr-fill-muted h-9 rounded-xl px-3 text-xs font-bold" @click="showCode = !showCode">
                {{ showCode ? 'Hide' : 'Show' }}
              </button>
              <button type="button" class="gr-fill-muted h-9 rounded-xl px-3 text-xs font-bold" :disabled="!names.recovery.value" @click="copyCode">
                {{ codeCopied ? 'Copied' : 'Copy' }}
              </button>
            </div>
          </div>

          <div class="row !items-stretch sm:!items-center">
            <div class="row-text">
              <p class="row-title">Moving from another PC?</p>
              <p class="row-hint">Type the name you had and its recovery code, and it comes over to this one.</p>
            </div>
            <div class="flex shrink-0 flex-wrap gap-2">
              <input
                v-model="movingName"
                placeholder="jeay#01"
                autocomplete="off"
                class="h-9 w-28 rounded-xl border border-white/10 bg-black/40 px-3 text-xs outline-none focus:border-[rgb(var(--accent-rgb)/0.6)]"
              />
              <input
                v-model="movingCode"
                placeholder="XXXX-XXXX-XXXX-XXXX"
                autocomplete="off"
                class="h-9 w-44 rounded-xl border border-white/10 bg-black/40 px-3 font-mono text-xs outline-none focus:border-[rgb(var(--accent-rgb)/0.6)]"
              />
              <button
                type="button"
                class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold"
                :disabled="nameBusy || !movingName || !movingCode"
                @click="moveName"
              >
                Move it here
              </button>
            </div>
          </div>

          <p v-if="nameError" role="alert" class="mt-2 text-xs text-rose-300">{{ nameError }}</p>
        </section>

        <!-- Locked folders -->
        <section v-show="shown('locked')" id="locked" data-section="locked" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="folder" :size="15" /> Locked folders</h2>
          <p class="mb-3 text-xs text-stone-500">
            A locked folder's clips and screenshots are left out of Media until you enter the code. Right-click a game in Media to lock
            it.
          </p>

          <!-- Said plainly, because the word "lock" promises more than this does. -->
          <div class="mb-3 flex items-start gap-3 rounded-2xl bg-white/[0.04] p-3">
            <AppIcon name="comment" :size="15" class="mt-0.5 shrink-0 text-stone-400" />
            <p class="text-[11px] leading-5 text-stone-400">
              This hides things inside GetRekt. The files stay where they are and aren't encrypted, so anyone who opens the folder in
              Explorer still finds them. It's for a glance over your shoulder, not for keeping someone out.
            </p>
          </div>

          <div class="row !items-stretch sm:!items-center">
            <div class="row-text">
              <p class="row-title">{{ lock.state.value.hasCode ? 'Change the code' : 'Set a code' }}</p>
              <p class="row-hint">
                Four characters or more.
                <template v-if="lock.state.value.hasCode"> Leave the new one empty to remove the code and show everything again.</template>
              </p>
            </div>
            <div class="flex shrink-0 flex-wrap gap-2">
              <input
                v-if="lock.state.value.hasCode"
                v-model="codeNow"
                type="password"
                placeholder="Current"
                autocomplete="off"
                class="h-9 w-28 rounded-xl border border-white/10 bg-black/40 px-3 text-xs outline-none focus:border-[rgb(var(--accent-rgb)/0.6)]"
              />
              <input
                v-model="codeNext"
                type="password"
                :placeholder="lock.state.value.hasCode ? 'New' : 'Code'"
                autocomplete="off"
                class="h-9 w-28 rounded-xl border border-white/10 bg-black/40 px-3 text-xs outline-none focus:border-[rgb(var(--accent-rgb)/0.6)]"
              />
              <button type="button" class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold" :disabled="lockBusy" @click="saveCode">
                Save
              </button>
            </div>
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Hide them in Explorer too</p>
              <p class="row-hint">
                Marks the folders hidden in Windows, so they don't show in Explorer either — unless "show hidden files" is on, which it
                is for plenty of people.
              </p>
            </div>
            <ToggleSwitch
              label="Hide them in Explorer too"
              :model-value="lock.state.value.hideInExplorer"
              @update:model-value="lock.setHideInExplorer($event)"
            />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Locked right now</p>
              <p class="row-hint">
                <template v-if="!lock.state.value.folders.length">Nothing yet. Right-click a game in Media to lock it.</template>
                <template v-else-if="lock.state.value.unlocked">Open until GetRekt closes.</template>
                <template v-else>Hidden. Enter the code to see them.</template>
              </p>
            </div>
            <div class="flex shrink-0 flex-wrap justify-end gap-2">
              <button
                v-for="folder in lock.state.value.folders"
                :key="folder"
                type="button"
                class="gr-fill-muted h-9 rounded-xl px-3 text-xs font-bold"
                :title="`Unlock ${folder}`"
                @click="unlockFolder(folder)"
              >
                {{ folder }}
                <AppIcon name="close" :size="11" class="ml-1 inline opacity-70" />
              </button>
              <button
                v-if="lock.state.value.unlocked && lock.state.value.folders.length"
                type="button"
                class="gr-fill-soft h-9 rounded-xl px-4 text-xs font-bold"
                @click="lock.relock()"
              >
                Hide them again
              </button>
            </div>
          </div>

          <p v-if="lockError" role="alert" class="mt-2 text-xs text-rose-300">{{ lockError }}</p>
        </section>

        <section v-show="shown('general')" id="general" data-section="general" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="sliders" :size="15" /> General</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Recording island</p>
              <p class="row-hint">The timer pill at the top of the screen. It never shows up in your clips.</p>
            </div>
            <ToggleSwitch label="Recording island" :model-value="settings.showIsland" @update:model-value="update({ showIsland: $event })" />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Reverse scrolling</p>
              <p class="row-hint">
                In the media viewer, scrolling down goes to the one before instead of the next one. For anyone whose mouse feels
                backwards here.
              </p>
            </div>
            <ToggleSwitch label="Reverse scrolling" :model-value="settings.invertScroll" @update:model-value="update({ invertScroll: $event })" />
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
              <p class="row-title">Friends coming and going</p>
              <p class="row-hint">A chime when a friend's PC comes up, and another when it goes away. Needs Sound effects on.</p>
            </div>
            <ToggleSwitch
              label="Friend chimes"
              :model-value="settings.friendSounds"
              @update:model-value="update({ friendSounds: $event })"
            />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Start with Windows</p>
              <p class="row-hint">Opens straight to the tray when you sign in, so Reclip is ready without opening anything. Nothing is saved until you press the Reclip key.</p>
            </div>
            <ToggleSwitch
              label="Start with Windows"
              :model-value="settings.startWithWindows"
              @update:model-value="update({ startWithWindows: $event })"
            />
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Discord status</p>
              <p class="row-hint">
                Rich presence (RPC): shows the game you’re clipping on your Discord profile, with a link to get GetRekt. Off tells
                Discord nothing at all. Other windows stay private either way.
              </p>
            </div>
            <ToggleSwitch label="Discord status" :model-value="settings.discordPresence" @update:model-value="update({ discordPresence: $event })" />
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

        <!-- About & updates -->
        <section v-show="shown('updates')" id="updates" data-section="updates" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="refresh" :size="15" /> Updates</h2>

          <div class="row">
            <div class="row-text">
              <p class="row-title">GetRekt {{ updates.version.value ? `v${updates.version.value}` : '' }}</p>
              <p class="row-hint" aria-live="polite">{{ updateHint }}</p>
            </div>
            <button
              v-if="updates.available.value"
              type="button"
              class="btn-muted gr-fill-soft"
              :disabled="updates.installing.value"
              @click="updates.install()"
            >
              {{ updates.installing.value ? 'Updating…' : 'Install & relaunch' }}
            </button>
            <button v-else type="button" class="btn-muted gr-fill-muted" :disabled="updates.checking.value" @click="updates.check()">
              {{ updates.checking.value ? 'Checking…' : 'Check now' }}
            </button>
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Downloads</p>
              <p class="row-hint">Installer downloads from GitHub, including in-app updates.</p>
            </div>
            <div class="self-end sm:self-auto">
              <div v-if="downloads.stats.value" class="text-right">
                <p class="text-lg leading-tight font-black tabular-nums">{{ downloads.stats.value.total.toLocaleString() }}</p>
                <p v-if="downloads.stats.value.latestTag" class="text-[11px] text-stone-500 tabular-nums">
                  {{ downloads.stats.value.latest.toLocaleString() }} of {{ downloads.stats.value.latestTag }}
                </p>
              </div>
              <p v-else class="text-sm text-stone-500">{{ downloads.loading.value ? 'Loading…' : '—' }}</p>
            </div>
          </div>

          <div v-if="updates.available.value?.notes" class="row !block">
            <p class="gr-label mb-2">What’s new in v{{ updates.available.value.version }}</p>
            <p class="text-sm leading-relaxed whitespace-pre-line text-stone-300">{{ updates.available.value.notes }}</p>
          </div>
        </section>

        <!-- Support -->
        <section v-show="shown('support')" id="support" data-section="support" class="pane gr-card rounded-3xl p-4 sm:p-6">
          <h2 class="section-title"><AppIcon name="comment" :size="15" /> Support</h2>
          <p class="mb-2 text-xs text-stone-500">
            Something not working? Send us your log. It records what GetRekt did and any errors: never your clips, passwords,
            sign-ins or anything the voice command hears.
          </p>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Export log</p>
              <p class="row-hint">Saves one text file to your Desktop, ready to send us on Discord.</p>
            </div>
            <button type="button" class="btn-muted gr-fill-soft" :disabled="exportingLog" @click="exportLog">
              {{ exportingLog ? 'Saving…' : 'Export log' }}
            </button>
          </div>
          <div v-if="exportedLog" class="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-xl bg-emerald-400/[0.06] px-3 py-2.5 text-xs">
            <span class="font-bold text-emerald-300">Saved</span>
            <span class="min-w-0 flex-1 truncate text-stone-300 select-text" :title="exportedLog">{{ exportedLog }}</span>
            <button type="button" class="font-bold text-stone-300 hover:text-white" @click="invoke('reveal_log', { path: exportedLog })">Show in folder</button>
            <button type="button" class="font-bold text-stone-300 hover:text-white" @click="copyText(exportedLog, 'Log path')">Copy path</button>
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">How GetRekt works</p>
              <p class="row-hint">The welcome tour: Reclip, recording, editing and posting, in six steps.</p>
            </div>
            <button type="button" class="btn-muted gr-fill-muted" @click="save({ onboardingSeen: false })">Show me again</button>
          </div>

          <div class="row">
            <div class="row-text">
              <p class="row-title">Get help</p>
              <p class="row-hint">Ask in the GetRekt Discord and attach your log.</p>
              <p v-if="logsFolder" class="row-hint truncate select-text" :title="logsFolder">Logs are kept in {{ logsFolder }}</p>
            </div>
            <div class="flex shrink-0 gap-2">
              <button type="button" class="btn-muted gr-fill-muted" @click="invoke('open_logs_folder')">Logs folder</button>
              <button type="button" class="btn-muted gr-fill-muted" @click="invoke('open_posted', { url: 'https://discord.gg/ctRBtskn6T' })">Open Discord</button>
            </div>
          </div>
        </section>
        </div>
      </main>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.section-title {
  @apply mb-2 flex items-center gap-2 text-sm font-black tracking-wide text-[rgb(var(--accent-tint-rgb))] uppercase;
}
.row {
  @apply flex flex-col items-stretch gap-3 border-white/[0.05] py-4 sm:flex-row sm:items-center sm:justify-between sm:gap-6;
}
/* A divider only between rows that are showing, so search results don't start with one. */
.row:not([hidden]) ~ .row:not([hidden]) {
  @apply border-t;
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
.nav {
  @apply -mx-3 flex gap-1.5 overflow-x-auto px-3 pb-1 md:mx-0 md:flex-col md:gap-0.5 md:overflow-visible md:px-0 md:pb-0;
  scrollbar-width: none;
}
.nav-item {
  @apply flex shrink-0 items-center gap-2 rounded-full bg-white/[0.04] px-3.5 py-2 text-[13px] font-bold whitespace-nowrap text-stone-400 transition-colors hover:text-white md:gap-3 md:rounded-xl md:bg-transparent md:px-3 md:py-2.5 md:text-sm md:hover:bg-white/[0.04];
}
.nav-active {
  @apply bg-white/[0.08] text-white md:bg-white/[0.07];
}
.nav-active > :deep(svg) {
  @apply text-[rgb(var(--accent-tint-rgb))];
}
.nav-dim {
  @apply opacity-40;
}
.search {
  @apply mb-5 flex h-11 items-center gap-2.5 rounded-2xl border border-white/[0.06] bg-white/[0.03] px-3.5 transition-colors focus-within:border-white/15;
}
.search input::-webkit-search-cancel-button {
  display: none;
}
/* Plays each time a section is shown (display: none restarts it); runs once, never loops. */
.pane {
  animation: pane-in 0.18s ease-out;
}
@keyframes pane-in {
  from {
    opacity: 0;
    transform: translateY(4px);
  }
}
.btn-muted {
  @apply h-9 rounded-xl px-3.5 text-xs font-bold transition-all active:scale-95;
}
</style>
