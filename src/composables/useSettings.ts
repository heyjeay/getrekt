import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'

export type CaptureTarget =
  | { mode: 'auto' }
  | { mode: 'display'; index: number }
  | { mode: 'window'; process: string; title: string }

export type SystemAudio = 'all' | 'app' | 'off'
export type Quality = 'low' | 'medium' | 'high'

export interface Hotkeys {
  /** Save the instant replay buffer */
  replay: string
  record: string
  pause: string
  /** Screenshot of whatever is being recorded. Empty means the key is off. */
  shot: string
  /** Screenshot of an area dragged out with the mouse. */
  shotRegion: string
  /** Screenshot of the whole screen the mouse is on. */
  shotScreen: string
  /** Turns recording off and on entirely. Empty means the key is off. */
  recordingSwitch: string
}

export interface Friend {
  id: string
  name: string
  baseUrl: string
  key: string
}

/** What the voice setup learned about how this person says "clip that". */
export interface VoiceProfile {
  speechMinDb: number
  /** How far above the room's noise speech must be; under 12 means it hears you from further away. */
  speechOverFloorDb: number
  phrases: string[]
  trainedAt: number
}

export interface AppSettings {
  target: CaptureTarget
  systemAudio: SystemAudio
  /** Backend bookkeeping for the move to app-only audio; sent back untouched so it isn't re-run. */
  appAudioMigrated: boolean
  /** Output device id to capture; null picks the real output automatically. */
  audioOutput: string | null
  microphone: boolean
  fps: 30 | 60
  quality: Quality
  showCursor: boolean
  outputDir: string | null
  hotkeys: Hotkeys
  /** Whether GetRekt may record at all. Off stops the Reclip buffer too. */
  recordingEnabled: boolean
  minimizeOnRecord: boolean
  showIsland: boolean
  /** Scrolling in the viewer goes the other way. */
  invertScroll: boolean
  soundEffects: boolean
  /** Chime when a friend comes online or goes offline. */
  friendSounds: boolean
  /** Rich Presence on the user's Discord profile. */
  discordPresence: boolean
  /** Launch with Windows, straight to the tray. */
  startWithWindows: boolean
  replayEnabled: boolean
  replaySeconds: number
  /** Backend settings migration marker; sent back untouched. */
  version: number
  sharingEnabled: boolean
  sharePort: number
  /** Use a Cloudflare tunnel when the router won't forward the port. */
  tunnelEnabled: boolean
  shareKey: string
  clientId: string
  displayName: string
  friends: Friend[]
  /** Discord channels clips can be posted to, by webhook link. */
  discordWebhooks: { name: string; url: string }[]
  /** Listen for "clip that" on the microphone. */
  /** The welcome tour has been shown; Settings → Support brings it back. */
  onboardingSeen: boolean
  voiceClip: boolean
  /** Microphone the voice command listens to, by device id; null follows the Windows default. */
  voiceMic: string | null
  voiceProfile: VoiceProfile | null
  /** Where screenshots are saved. null means Pictures\GetRekt. */
  screenshotDir: string | null
  /** Put every screenshot on the clipboard as well. */
  screenshotCopy: boolean
  /** Take the Print Screen key from Windows' Snipping Tool so the hotkey works. */
  takePrintScreen: boolean
  /** What the plain screenshot key captures. */
  screenshotTarget: 'window' | 'source' | 'screen'
  /** Keep each app's screenshots in its own folder. */
  screenshotAppFolders: boolean
  /** Handle HDR screens properly, so shots aren't washed out. */
  screenshotHdr: boolean
  /** Keep each game's clips in its own folder. */
  clipAppFolders: boolean
  /** Record over the whole 0-255 range instead of what players expect. */
  clipFullRange: boolean
  /** Discord webhook links a voice clip is posted to; empty just Reclips. */
  voiceDestinations: string[]
  /** Post every Reclip (the Reclip key or "clip that") after a 5-second countdown. */
  autoPost: boolean
  autoPostYoutube: boolean
  autoPostTiktok: boolean
}

export const defaultHotkeys: Hotkeys = {
  replay: 'F4',
  record: 'F5',
  pause: 'Shift+F5',
  shot: 'PrintScreen',
  shotRegion: 'Shift+PrintScreen',
  shotScreen: 'Ctrl+PrintScreen',
  recordingSwitch: 'F10',
}

// Mirrors AppSettings::default in Rust so the first paint is right before the load resolves.
const settings = ref<AppSettings>({
  target: { mode: 'auto' },
  systemAudio: 'app',
  appAudioMigrated: true,
  audioOutput: null,
  microphone: false,
  fps: 60,
  quality: 'medium',
  showCursor: true,
  outputDir: null,
  hotkeys: { ...defaultHotkeys },
  recordingEnabled: true,
  minimizeOnRecord: true,
  showIsland: true,
  invertScroll: false,
  soundEffects: true,
  friendSounds: true,
  discordPresence: true,
  startWithWindows: true,
  replayEnabled: true,
  replaySeconds: 30,
  version: 2,
  sharingEnabled: false,
  sharePort: 47800,
  tunnelEnabled: true,
  shareKey: '',
  clientId: '',
  displayName: '',
  friends: [],
  discordWebhooks: [],
  onboardingSeen: true,
  voiceClip: false,
  voiceMic: null,
  voiceProfile: null,
  screenshotDir: null,
  screenshotCopy: true,
  takePrintScreen: true,
  screenshotTarget: 'window',
  screenshotAppFolders: true,
  screenshotHdr: true,
  clipAppFolders: true,
  clipFullRange: false,
  voiceDestinations: [],
  autoPost: false,
  autoPostYoutube: false,
  autoPostTiktok: false,
})
const loaded = ref(false)
let pending: Promise<void> | undefined

function load() {
  pending ??= (async () => {
    // Saves made by the backend itself (turning sharing on, a voice setup) arrive here. Without
    // this, the next setting saved from this window would send the old values back over them.
    await listen<AppSettings>('settings://changed', (event) => {
      settings.value = event.payload
    })
    settings.value = await invoke<AppSettings>('get_settings')
    loaded.value = true
  })()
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
