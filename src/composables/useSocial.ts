import { computed, onScopeDispose, ref, watch } from 'vue'
import { connect, getIdentity, type ServerMessage } from '@/p2p/connection'
import type { HostRef, Participant, Reply } from '@/p2p/host'

export type { Participant, Reply }

export interface ClipStats {
  likes: number
  views: number
  liked: boolean
}

export function formatCount(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10_000 ? 1 : 2).replace(/\.?0+$/, '')}k` : String(n)
}

export function formatTime(ms: number) {
  return new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }).toLowerCase()
}

const TYPING_SHOWN_MS = 3000
const TYPING_SEND_GAP_MS = 1500

/**
 * Replies, likes and presence for one clip, live from the PC that owns it. Nothing goes through a
 * server anywhere else: the host PC stores the thread and relays it to everyone watching.
 */
export function useSocial(host: HostRef | null, clipId: string, initial?: Partial<ClipStats>) {
  const replies = ref<Reply[]>([])
  const participants = ref<Participant[]>([])
  const typing = ref<string | null>(null)
  const stats = ref<ClipStats>({ likes: initial?.likes ?? 0, views: initial?.views ?? 0, liked: false })
  const loaded = ref(false)
  const error = ref<string | null>(null)

  let typingTimer: number | undefined
  let lastTypingSent = 0

  const connection = host ? connect(host) : null
  const state = computed(() => (connection ? connection.state.value : 'offline'))

  function handle(message: ServerMessage) {
    switch (message.type) {
      case 'thread':
        replies.value = message.replies as Reply[]
        stats.value = { likes: message.likes as number, views: message.views as number, liked: message.liked as boolean }
        loaded.value = true
        error.value = null
        break
      case 'reply': {
        const reply = message.reply as Reply
        if (!replies.value.some((r) => r.id === reply.id)) replies.value.push(reply)
        if (typing.value === reply.author) typing.value = null
        break
      }
      case 'presence':
        participants.value = message.participants as Participant[]
        break
      case 'typing':
        typing.value = message.name as string
        clearTimeout(typingTimer)
        typingTimer = window.setTimeout(() => (typing.value = null), TYPING_SHOWN_MS)
        break
      case 'stats':
        stats.value = { ...stats.value, likes: message.likes as number, views: message.views as number }
        break
      case 'error':
        error.value = message.message as string
        break
    }
  }

  const leave = connection?.join(clipId, handle)

  // A reconnect re-joins and the host sends a fresh snapshot; until then, show we're not live.
  watch(state, (next) => {
    if (next !== 'open') participants.value = []
  })

  function send(body: string) {
    const text = body.trim()
    if (!text || !connection) return
    connection.send({ type: 'reply', clipId, body: text })
  }

  function toggleLike() {
    if (!connection) return
    const liked = !stats.value.liked
    // Optimistic; the host broadcasts the real count straight after.
    stats.value = { ...stats.value, liked, likes: Math.max(0, stats.value.likes + (liked ? 1 : -1)) }
    connection.send({ type: 'like', clipId, liked })
  }

  function notifyTyping() {
    if (!connection || Date.now() - lastTypingSent < TYPING_SEND_GAP_MS) return
    lastTypingSent = Date.now()
    connection.send({ type: 'typing', clipId })
  }

  onScopeDispose(() => {
    leave?.()
    clearTimeout(typingTimer)
  })

  return {
    replies: computed(() => replies.value.map((reply) => ({ ...reply, self: reply.authorId === getIdentity().clientId }))),
    participants,
    typing,
    stats,
    state,
    loaded,
    error,
    send,
    toggleLike,
    notifyTyping,
  }
}
