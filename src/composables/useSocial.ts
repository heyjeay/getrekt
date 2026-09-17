import { computed, onScopeDispose, ref, type Ref } from 'vue'
import { api, apiEnabled } from '@/services/api'
import { log } from '@/config'

export interface Reply {
  id: string
  author: string
  avatar?: string
  body: string
  sentAt: number
  self?: boolean
}

export interface Participant {
  name: string
  avatar?: string
  role: 'Creator' | 'Viewer'
  online: boolean
}

export interface ClipStats {
  likes: number
  comments: number
  shares: number
  liked: boolean
}

interface Thread {
  replies: Ref<Reply[]>
  typing: Ref<string | null>
  stats: Ref<ClipStats>
  loaded: boolean
}

// Threads survive navigating between clips; they're small and per-session.
const threads = new Map<string, Thread>()

const minutesAgo = (m: number) => Date.now() - m * 60_000

function seed(clipId: string): Thread {
  const hash = [...clipId].reduce((acc, c) => (acc * 31 + c.charCodeAt(0)) >>> 0, 7)
  return {
    replies: ref<Reply[]>(
      apiEnabled
        ? []
        : [
            { id: 'r1', author: 'Caesy', body: 'Hello Guys! I am a Fortnite player', sentAt: minutesAgo(4) },
            { id: 'r2', author: 'John', body: 'Hey me too! 👍', sentAt: minutesAgo(3) },
            { id: 'r3', author: 'You', body: 'Let’s play some time!', sentAt: minutesAgo(2), self: true },
            {
              id: 'r4',
              author: 'Jack',
              body: 'Long reply back message Long reply back message Long reply back message Long reply back',
              sentAt: minutesAgo(1),
            },
          ],
    ),
    typing: ref<string | null>(null),
    stats: ref<ClipStats>({
      likes: 1_000 + (hash % 20_000),
      comments: 50 + (hash % 900),
      shares: 10 + (hash % 120),
      liked: false,
    }),
    loaded: !apiEnabled,
  }
}

export function formatCount(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10_000 ? 1 : 2).replace(/\.?0+$/, '')}k` : String(n)
}

export function formatTime(ms: number) {
  return new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }).toLowerCase()
}

/**
 * Replies, participants and engagement for one clip. Runs on seeded mock data until
 * VITE_API_URL is set; the api branch documents the contract the backend needs.
 */
export function useSocial(clipId: string) {
  let thread = threads.get(clipId)
  if (!thread) {
    thread = seed(clipId)
    threads.set(clipId, thread)
  }
  const { replies, typing, stats } = thread
  const timers = new Set<number>()

  const participants = computed<Participant[]>(() => {
    const names = [...new Set(replies.value.map((r) => r.author))]
    return names.map((name) => ({
      name,
      role: name === 'You' ? 'Creator' : 'Viewer',
      online: name === 'You' || typing.value === name || name.length % 2 === 0,
    }))
  })

  async function load() {
    if (thread!.loaded) return
    const { data } = await api.get<Reply[]>(`/clips/${clipId}/replies`)
    replies.value = data
    thread!.loaded = true
  }

  function later(ms: number, fn: () => void) {
    const id = window.setTimeout(() => {
      timers.delete(id)
      fn()
    }, ms)
    timers.add(id)
  }

  async function send(body: string) {
    const text = body.trim()
    if (!text) return
    const reply: Reply = { id: crypto.randomUUID(), author: 'You', body: text, sentAt: Date.now(), self: true }
    replies.value.push(reply)

    if (apiEnabled) {
      await api.post(`/clips/${clipId}/replies`, { body: text })
      return
    }

    // Mock a friend answering so the thread feels alive.
    later(900, () => (typing.value = 'John'))
    later(2600, () => {
      typing.value = null
      replies.value.push({ id: crypto.randomUUID(), author: 'John', body: 'GG 🔥 send me an invite', sentAt: Date.now() })
    })
    log('reply sent', clipId)
  }

  async function toggleLike() {
    const s = stats.value
    s.liked = !s.liked
    s.likes += s.liked ? 1 : -1
    if (apiEnabled) await api.post(`/clips/${clipId}/like`, { liked: s.liked })
  }

  // Pending mock timers belong to the component that created them.
  onScopeDispose(() => {
    timers.forEach(clearTimeout)
    timers.clear()
    typing.value = null
  })

  return { replies, participants, typing, stats, load, send, toggleLike }
}
