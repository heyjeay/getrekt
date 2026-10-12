import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'

/**
 * Adding friends by name, like Jeay#1123.
 *
 * A name only ever leads to somebody's PC, never to the key that opens their clips — so adding
 * someone is a knock on their door rather than a helping of yourself. They see who it is and say
 * yes, and only then do the two PCs swap keys.
 */
export interface FriendRequest {
  id: string
  name: string
  handle: string
  url: string
  at: number
}

/** How a knock went: straight there, or left for them to find when they're next on. */
export interface Asked {
  handle: string
  delivered: boolean
}

export interface SentRequest {
  id: string
  handle: string
  at: number
}

/** The code that moves your name to another PC. Shown on request, never sent anywhere but the
 *  directory, and only as a hash. */
const recovery = ref('')

const waiting = ref<FriendRequest[]>([])
const sent = ref<SentRequest[]>([])
const myHandle = ref('')
let listening = false

async function refresh() {
  const book = await invoke<{ waiting: FriendRequest[]; sent: SentRequest[] }>('friend_requests').catch((e) => {
    log('friend requests failed', e)
    return { waiting: [], sent: [] }
  })
  waiting.value = book.waiting ?? []
  sent.value = book.sent ?? []
}

export function useFriendRequests() {
  return {
    waiting,
    sent,
    myHandle,
    recovery,
    refresh,
    /** This PC's own name, claimed the first time it's asked for. */
    async loadHandle() {
      myHandle.value = await invoke<string>('my_handle').catch((e) => {
        log('could not claim a name', e)
        return ''
      })
      const mine = await invoke<{ handle: string; recovery: string }>('my_name').catch(() => null)
      recovery.value = mine?.recovery ?? ''
      return myHandle.value
    },

    /** Moves a name from another PC onto this one. */
    async recoverName(name: string, code: string) {
      myHandle.value = await invoke<string>('recover_name', { name, code })
      const mine = await invoke<{ handle: string; recovery: string }>('my_name').catch(() => null)
      recovery.value = mine?.recovery ?? ''
      return myHandle.value
    },
    async rename(wanted: string) {
      myHandle.value = await invoke<string>('change_handle', { wanted })
      return myHandle.value
    },
    /** Knocks on whoever goes by this name. Throws with something sayable when it can't. */
    async ask(name: string): Promise<Asked> {
      const asked = await invoke<Asked>('ask_to_be_friends', { name })
      await refresh()
      return asked
    },
    async accept(id: string) {
      await invoke('accept_friend', { id })
      await refresh()
    },
    async decline(id: string) {
      await invoke('decline_friend', { id })
      await refresh()
    },
    /** Asks the PCs we've knocked on whether they've said yes yet. */
    async collect() {
      const added = await invoke<number>('collect_friend_answers').catch(() => 0)
      if (added) await refresh()
      return added
    },
    /** Keeps the list in step with knocks that arrive while the app is open. */
    watch() {
      if (listening) return
      listening = true
      listen('friends://requests', refresh).catch((e) => log('request listener failed', e))
      refresh()
    },
  }
}
