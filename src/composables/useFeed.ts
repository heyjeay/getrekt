import { computed, ref } from 'vue'
import { useSharing } from './useSharing'
import { useFriends } from './useFriends'
import { fetchHost, HostError, SHOT_ROOM, type HostRef, type PublicClip, type PublicShot } from '@/p2p/host'
import { lookup } from '@/p2p/phonebook'
import { log } from '@/config'

/**
 * One thing in the feed. Clips and screenshots share the list, so `kind` says which of the two
 * is filled in, and `at` is what they're sorted by regardless.
 */
export interface FeedPost {
  /** Unique across PCs: host id + the clip or screenshot's own id */
  key: string
  kind: 'clip' | 'shot'
  clip?: PublicClip
  shot?: PublicShot
  host: HostRef
  author: string
  mine: boolean
  at: number
  /**
   * Where this one's likes and replies live on the owner's PC. A clip is its own id; a screenshot
   * is prefixed, so the two can't collide in the same room list.
   */
  room: string
}

export interface FeedSource {
  id: string
  name: string
  mine: boolean
  state: 'loading' | 'online' | 'offline' | 'unauthorized'
}

const posts = ref<FeedPost[]>([])
const sources = ref<FeedSource[]>([])
const loading = ref(false)
let generation = 0

/**
 * Everyone's posted clips, each fetched straight from the PC that has it: yours from this machine's
 * server, friends' from theirs. A friend whose PC is off just drops out until next refresh.
 */
export function useFeed() {
  const { localHost, status } = useSharing()
  const { friends, rememberAddress } = useFriends()

  async function refresh() {
    const run = ++generation
    loading.value = true
    const hosts: { id: string; name: string; host: HostRef; mine: boolean }[] = []
    if (localHost.value) hosts.push({ id: 'me', name: status.value?.name ?? 'You', host: localHost.value, mine: true })
    for (const friend of friends.value) hosts.push({ id: friend.id, name: friend.name, host: { baseUrl: friend.baseUrl, key: friend.key }, mine: false })

    sources.value = hosts.map(({ id, name, mine }) => ({ id, name, mine, state: 'loading' }))
    const results = await Promise.allSettled(hosts.map(({ host }) => fetchHost(host)))
    if (run !== generation) return

    const next: FeedPost[] = []
    results.forEach((result, i) => {
      const { id, host, mine } = hosts[i]
      const source = sources.value[i]
      if (result.status === 'rejected') {
        source.state = result.reason instanceof HostError && result.reason.kind === 'unauthorized' ? 'unauthorized' : 'offline'
        log('feed source failed', id, result.reason)
        return
      }
      source.state = 'online'
      // Friends rename themselves; show what their PC says now.
      if (!mine) source.name = result.value.name
      const author = mine ? 'You' : result.value.name
      for (const clip of result.value.clips) {
        next.push({ key: `${result.value.id}:c:${clip.id}`, kind: 'clip', clip, host, author, mine, at: clip.createdAt, room: clip.id })
      }
      for (const shot of result.value.shots ?? []) {
        next.push({ key: `${result.value.id}:s:${shot.id}`, kind: 'shot', shot, host, author, mine, at: shot.createdAt, room: SHOT_ROOM + shot.id })
      }
    })
    // A friend who looks offline has usually just moved: a tunnel hands their PC a new address
    // every restart. The phonebook knows where they went, so ask before writing them off.
    const strays = sources.value.map((source, i) => ({ source, i })).filter(({ source, i }) => source.state === 'offline' && !hosts[i].mine)
    await Promise.all(
      strays.map(async ({ source, i }) => {
        const { id, host } = hosts[i]
        const moved = await lookup(id)
        if (!moved || moved === host.baseUrl) return
        try {
          const info = await fetchHost({ baseUrl: moved, key: host.key })
          if (run !== generation) return
          source.state = 'online'
          source.name = info.name
          await rememberAddress(id, moved)
          const found = { baseUrl: moved, key: host.key }
          for (const clip of info.clips) {
            next.push({ key: `${info.id}:c:${clip.id}`, kind: 'clip', clip, host: found, author: info.name, mine: false, at: clip.createdAt, room: clip.id })
          }
          for (const shot of info.shots ?? []) {
            next.push({ key: `${info.id}:s:${shot.id}`, kind: 'shot', shot, host: found, author: info.name, mine: false, at: shot.createdAt, room: SHOT_ROOM + shot.id })
          }
        } catch (error) {
          log('friend still unreachable at their new address', id, error)
        }
      }),
    )
    if (run !== generation) return

    posts.value = next.sort((a, b) => b.at - a.at)
    loading.value = false
  }

  return {
    posts,
    sources,
    loading,
    refresh,
    friendsOnline: computed(() => sources.value.filter((s) => !s.mine && s.state === 'online').length),
  }
}
