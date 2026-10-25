import { computed } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { useSettings, keycaps } from './useSettings'
import { useNotch } from './useNotch'
import { log } from '@/config'

/**
 * The master switch: whether GetRekt may record at all.
 *
 * Off stops a recording in progress and the Reclip buffer with it, so nothing is being captured
 * in the background either. A switch that left the buffer running would not be off in the sense
 * anybody means when they reach for it.
 *
 * Both the key and the toggle in the dropdown go through the same command, so the backend is the
 * one deciding and the window only ever reflects what it was told. The notch message comes from
 * an event rather than from whoever clicked, which is what makes the key work the same when the
 * window is behind a game and nobody clicked anything.
 */

let listening = false

export function useRecordingSwitch() {
  const { settings } = useSettings()
  const { notify } = useNotch()

  /** What to call the key in a tooltip, in the shape the rest of the app writes keys. */
  const keyLabel = computed(() => {
    const key = settings.value.hotkeys.recordingSwitch
    return key ? keycaps(key).join(' + ') : 'no key set'
  })

  /** Starts listening once, so the notch says what happened however the switch was thrown. */
  function watch() {
    if (listening) return
    listening = true
    listen<boolean>('recording://switch', (event) => {
      const on = event.payload
      notify({
        title: on ? 'Recording back on' : 'Recording off',
        detail: on
          ? 'Hotkeys and the Reclip buffer are working again'
          : 'Nothing is being recorded, and the Reclip buffer has stopped',
        icon: on ? 'record' : 'stop',
        tone: on ? 'good' : undefined,
      })
    }).catch((e) => log('recording switch listener failed', e))
  }

  return {
    allowed: computed(() => settings.value.recordingEnabled),
    keyLabel,
    watch,

    /** Leaves it to the backend, which stops whatever is running and tells everyone. */
    async setAllowed(on: boolean) {
      try {
        await invoke('set_recording_allowed_command', { on })
      } catch (e) {
        log('could not move the recording switch', e)
        notify({ title: "Couldn't change that", detail: String(e), tone: 'bad' })
      }
    },
  }
}
