import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { log } from '@/config'

export type CaptureTarget =
  | { mode: 'auto' }
  | { mode: 'display'; index: number }
  | { mode: 'window'; process: string; title: string }

export type SystemAudio = 'all' | 'app' | 'off'
export type Quality = 'low' | 'medium' | 'high'

export interface Hotkeys {
  record: string
  pause: string
}

export interface AppSettings {
  target: CaptureTarget
  systemAudio: SystemAudio
  /** Output device id to capture; null picks the real output automatically. */
  audioOutput: string | null
  microphone: boolean
  fps: 30 | 60
  quality: Quality
  showCursor: boolean
  outputDir: string | null
  hotkeys: Hotkeys
  minimizeOnRecord: boolean
  showIsland: boolean
  soundEffects: boolean
}

export const defaultHotkeys: Hotkeys = { record: 'F4', pause: 'Shift+F4' }

// Mirrors AppSettings::default in Rust so the first paint is right before the load resolves.
const settings = ref<AppSettings>({
  target: { mode: 'auto' },
  systemAudio: 'all',
  audioOutput: null,
  microphone: false,
  fps: 60,
  quality: 'medium',
  showCursor: true,
  outputDir: null,
  hotkeys: { ...defaultHotkeys },
  minimizeOnRecord: true,
  showIsland: true,
  soundEffects: true,
})
const loaded = ref(false)
let pending: Promise<void> | undefined

function load() {
  pending ??= invoke<AppSettings>('get_settings').then((value) => {
    settings.value = value
    loaded.value = true
  })
  return pending
}

/** Saves a partial change. Rejects with the backend's message (e.g. a hotkey already taken). */
async function save(patch: Partial<AppSettings>) {
  settings.value = await invoke<AppSettings>('set_settings', { value: { ...settings.value, ...patch } })
  log('settings saved', patch)
}

/** Human-readable keycaps for a stored hotkey, e.g. "Ctrl+KeyR" -> ["Ctrl", "R"]. */
export function keycaps(hotkey: string) {
  return hotkey.split('+').map((part) => part.replace(/^Key([A-Z])$/, '$1').replace(/^Digit(\d)$/, '$1'))
}

export function useSettings() {
  return { settings, loaded, load, save }
}
