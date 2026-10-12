import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useFriends } from './useFriends'
import { remembered } from './useRemembered'
import { fetchHost, HostError } from '@/p2p/host'
import { lookup } from '@/p2p/phonebook'
import { log } from '@/config'

/**
 * What each friend is up to, asked of their own PC.
 *
 * This is deliberately light: just the small bit of JSON their host serves, no clips, so it can be
 * asked for every half minute without costing anybody anything. A friend whose PC is off simply
 * shows as offline until it answers again.
 */
export interface FriendStatus {
  state: 'unknown' | 'online' | 'offline' | 'unauthorized'
  /** What their GetRekt calls them now, which wins over the name saved when they were added. */
  name?: string
  /** The game they're in, if they're letting friends see it. Games only, never window titles. */
  playing?: string | null
  recording: boolean
  /** When this was last answered, so the list can say how fresh it is. */
  at: number
}

/**
 * Whether the friends panel is showing. Shared rather than kept in the component, because the
 * page itself narrows to make room for it, and it's remembered between runs.
 */
export const panelOpen = remembered('friends.open', false)
/** How much room the panel takes, in one place so the page and the panel can't disagree. */
export const PANEL_WIDTH = '18rem'

/**
 * Made-up friends, for looking at the panel with something in it. Only ever available in a dev
 * build: `import.meta.env.DEV` is false in anything shipped, so this can't reach anybody.
 */
export const pretend = ref<{ id: string; name: string }[]>([])

const MADE_UP: { name: string; state: FriendStatus }[] = [
  { name: 'Jeay', state: { state: 'online', playing: 'The Finals', recording: true, at: 0 } },
  { name: 'ArinZima', state: { state: 'online', playing: 'FiveM', recording: false, at: 0 } },
  { name: 'benny_bagz', state: { state: 'online', playing: 'Marvel Rivals', recording: false, at: 0 } },
  { name: 'Chewy8113', state: { state: 'online', playing: null, recording: false, at: 0 } },
  { name: 'Stevepocalypse', state: { state: 'offline', recording: false, at: 0 } },
  { name: 'tecttaa', state: { state: 'offline', recording: false, at: 0 } },
  { name: 'KudosRP', state: { state: 'unauthorized', recording: false, at: 0 } },
]

/** Fills the list with the made-up lot, or clears them out again. */
export function showPretendFriends(on: boolean) {
  if (!import.meta.env.DEV) return
  pretend.value = on ? MADE_UP.map(({ name }, i) => ({ id: `pretend-${i}`, name })) : []
  for (const [i, made] of MADE_UP.entries()) {
    if (on) status.value[`pretend-${i}`] = { ...made.state, name: made.name, at: Date.now() }
    else delete status.value[`pretend-${i}`]
  }
}

const status = ref<Record<string, FriendStatus>>({})
const checking = ref(false)

/**
 * Who was up last time we looked, so a chime only goes off on an actual change. The first answer
 * about somebody is never a change — otherwise opening GetRekt would play one per friend already
 * online — so a friend has to have been seen at least once before either sound can happen.
 */
const wasOnline = new Map<string, boolean>()

/**
 * One chime of each kind at most, however many friends moved at once: five people leaving a
 * session together should sound like one thing happening, not five.
 */
function chimeFor(changes: { online: boolean }[]) {
  for (const online of [true, false]) {
    if (changes.some((change) => change.online === online)) invoke('friend_chime', { online }).catch(() => {})
  }
}

/** Compares a fresh round of answers against the last one, and sounds whatever changed. */
function soundChanges(fresh: Record<string, FriendStatus>) {
  const changes: { online: boolean }[] = []
  for (const [id, now] of Object.entries(fresh)) {
    // Only a PC that answered counts as online; a reset link is as good as away.
    const online = now.state === 'online'
    const before = wasOnline.get(id)
    wasOnline.set(id, online)
    if (before !== undefined && before !== online) changes.push({ online })
  }
  // Somebody removed shouldn't chime if they're ever added back.
  for (const id of [...wasOnline.keys()]) if (!(id in fresh)) wasOnline.delete(id)
  if (changes.length) chimeFor(changes)
}
let timer: number | undefined
let watchers = 0

/** How often the list refreshes itself while it's open. */
const EVERY_MS = 30_000

async function askOne(id: string, baseUrl: string, key: string): Promise<FriendStatus> {
  try {
    const info = await fetchHost({ baseUrl, key })
    return { state: 'online', name: info.name, playing: info.activity?.playing ?? null, recording: !!info.activity?.recording, at: Date.now() }
  } catch (e) {
    if (e instanceof HostError && e.kind === 'unauthorized') return { state: 'unauthorized', recording: false, at: Date.now() }
    // A tunnel hands their PC a new address every restart, so look before writing them off.
    const moved = await lookup(id).catch(() => null)
    if (moved && moved !== baseUrl) {
      try {
        const info = await fetchHost({ baseUrl: moved, key })
        return { state: 'online', name: info.name, playing: info.activity?.playing ?? null, recording: !!info.activity?.recording, at: Date.now() }
      } catch (again) {
        log('friend still unreachable after moving', id, again)
      }
    }
    return { state: 'offline', recording: false, at: Date.now() }
  }
}

export function useFriendStatus() {
  const { friends, rememberAddress } = useFriends()

  async function refresh() {
    if (checking.value) return
    checking.value = true
    try {
      const asked = await Promise.all(
        friends.value.map(async (friend) => [friend.id, await askOne(friend.id, friend.baseUrl, friend.key)] as const),
      )
      const fresh = Object.fromEntries(asked)
      soundChanges(fresh)
      status.value = fresh
      // Anyone found at a new address is worth remembering, so the Feed finds them first time.
      for (const friend of friends.value) {
        const moved = status.value[friend.id]
        if (moved?.state === 'online') await rememberAddress(friend.id, friend.baseUrl).catch(() => {})
      }
    } finally {
      checking.value = false
    }
  }

  /** Keeps it fresh while something is watching, and stops as soon as nothing is. */
  function watch() {
    watchers += 1
    if (watchers === 1) {
      refresh()
      timer = window.setInterval(refresh, EVERY_MS)
    }
    return () => {
      watchers = Math.max(0, watchers - 1)
      if (watchers === 0) {
        clearInterval(timer)
        timer = undefined
      }
    }
  }

  return { status, checking, refresh, watch }
}
