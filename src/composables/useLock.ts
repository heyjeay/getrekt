import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { log } from '@/config'

/**
 * Folders kept out of sight behind a code.
 *
 * Worth being clear about what this is: locked folders are left out of the library until the code
 * is entered, and can be marked hidden in Explorer too. The files themselves are untouched, so
 * anyone opening the folder outside GetRekt still finds them. It's for a glance over a shoulder.
 */
export interface LockState {
  hasCode: boolean
  unlocked: boolean
  folders: string[]
  hideInExplorer: boolean
}

const state = ref<LockState>({ hasCode: false, unlocked: false, folders: [], hideInExplorer: false })

/** The code prompt, and what to do once it's accepted. */
const asking = ref<{ title: string; then: () => void } | null>(null)

async function refresh() {
  state.value = await invoke<LockState>('lock_state').catch((e) => {
    log('lock state failed', e)
    return { hasCode: false, unlocked: false, folders: [], hideInExplorer: false }
  })
}

const isLocked = (folder: string) => state.value.folders.some((one) => one.toLowerCase() === folder.toLowerCase())

/** Runs something that needs the code, asking for it first when it hasn't been given yet. */
function withCode(title: string, then: () => void) {
  if (state.value.unlocked) return then()
  asking.value = { title, then }
}

export function useLock() {
  return {
    state,
    asking,
    refresh,
    isLocked,
    withCode,
    /** Returns false when the code was wrong, so the prompt can say so. */
    async unlock(code: string) {
      const right = await invoke<boolean>('lock_unlock', { code }).catch(() => false)
      if (right) await refresh()
      return right
    },
    async relock() {
      await invoke('lock_relock').catch(() => {})
      await refresh()
    },
    async setCode(current: string, next: string) {
      await invoke('lock_set_code', { current, next })
      await refresh()
    },
    async setLocked(folder: string, locked: boolean) {
      await invoke('lock_folder', { folder, locked })
      await refresh()
    },
    async setHideInExplorer(on: boolean) {
      await invoke('lock_hide_in_explorer', { on })
      await refresh()
    },
  }
}
