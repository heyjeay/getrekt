import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'
import { useSettings, type VoiceProfile } from './useSettings'

/** One "clip that" said during the voice setup. */
export interface VoiceTake {
  /** What the model wrote down. */
  heard: string
  levelDb: number
  overFloorDb: number
  verdict: 'understood' | 'learned' | 'notIt'
  /** What a learned take teaches, e.g. "click that". */
  phrase: string | null
}

export interface VoiceStatus {
  listening: boolean
  modelInstalled: boolean
  error: string | null
  lastHeard: string | null
}

const status = ref<VoiceStatus | null>(null)
let started: Promise<void> | undefined

/** Follows the voice command's status for this window's lifetime. */
function load() {
  started ??= (async () => {
    let updated = false
    await listen<VoiceStatus>('voice://status', (event) => {
      updated = true
      status.value = event.payload
    })
    const current = await invoke<VoiceStatus>('voice_status').catch((e) => {
      log('voice status failed', e)
      return null
    })
    // At startup the listener can start between the call and its reply; the event is newer.
    if (!updated) status.value = current
  })()
  return started
}

async function refresh() {
  status.value = await invoke<VoiceStatus>('refresh_voice')
}

/** Download progress of the voice model (0-100) while it's being fetched, else null. */
const downloading = ref<number | null>(null)
const error = ref('')

/** Turns "clip that" on or off. The first time, it fetches the small English model it listens with (78 MB). */
async function setEnabled(on: boolean) {
  const { save } = useSettings()
  error.value = ''
  if (on && !status.value?.modelInstalled) {
    downloading.value = 0
    const off = await listen<{ id: string; downloaded: number; total: number | null }>('captions://download', (event) => {
      if (event.payload.id === 'voice' && event.payload.total) {
        downloading.value = Math.round((event.payload.downloaded / event.payload.total) * 100)
      }
    })
    try {
      await invoke('download_caption_model', { model: 'voice' })
    } catch (e) {
      error.value = String(e)
      return
    } finally {
      off()
      downloading.value = null
    }
  }
  await save({ voiceClip: on })
  await refresh()
}

/** Starts the voice setup; `onTake` gets each phrase as it's heard. Returns the unsubscribe. */
async function startTraining(onTake: (take: VoiceTake) => void) {
  const off = await listen<VoiceTake>('voice://take', (event) => onTake(event.payload))
  try {
    await invoke('voice_training_start')
  } catch (e) {
    off()
    throw e
  }
  return off
}

/** Ends the setup, keeping what it learned when `save` is set. */
async function finishTraining(save: boolean) {
  return invoke<VoiceProfile | null>('voice_training_finish', { save })
}

async function resetProfile() {
  await invoke('voice_profile_reset')
}

export function useVoice() {
  return { status, load, refresh, setEnabled, downloading, error, startTraining, finishTraining, resetProfile }
}
