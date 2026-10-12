import { ref, type Ref } from 'vue'
import { hostKey, socketUrl, type HostRef } from './host'
import { log } from '@/config'

/** Messages a host PC sends. Everything clip-scoped carries `clipId`. */
export type ServerMessage = { type: string; clipId?: string; [field: string]: unknown }
type Listener = (message: ServerMessage) => void
export type ConnectionState = 'connecting' | 'open' | 'offline'

export interface Identity {
  clientId: string
  name: string
}

let identity: Identity = { clientId: '', name: 'Viewer' }
const connections = new Map<string, HostConnection>()

/** Who "you" are on every host. The app uses its install id; the watch page makes one per browser. */
export function setIdentity(next: Identity) {
  const renamed = next.name !== identity.name
  identity = next
  if (renamed) connections.forEach((connection) => connection.send({ type: 'rename', name: next.name }))
}

export function getIdentity() {
  return identity
}

/** Hang up this long after the last clip on a host closes, so flicking between clips reuses the socket. */
const IDLE_CLOSE_MS = 15_000
const MAX_RETRY_MS = 15_000

/**
 * One WebSocket per host PC, shared by every clip open on it. Reconnects with backoff and
 * re-joins its rooms, since friends' PCs come and go.
 */
export class HostConnection {
  readonly state: Ref<ConnectionState> = ref('connecting')
  private socket?: WebSocket
  private rooms = new Map<string, Set<Listener>>()
  private attempts = 0
  private retryTimer?: number
  private idleTimer?: number

  constructor(private host: HostRef) {}

  join(clipId: string, listener: Listener): () => void {
    clearTimeout(this.idleTimer)
    let listeners = this.rooms.get(clipId)
    if (!listeners) {
      listeners = new Set()
      this.rooms.set(clipId, listeners)
    }
    listeners.add(listener)
    // Join on every new listener, not just the first. The host only sends a clip's replies in
    // response to a join, so a second view of the same clip (e.g. a feed card plus its replies
    // panel) would otherwise start empty. Re-joining is idempotent on the host.
    this.send({ type: 'join', clipId })
    this.ensureOpen()

    return () => {
      const current = this.rooms.get(clipId)
      if (!current?.delete(listener) || current.size) return
      this.rooms.delete(clipId)
      this.send({ type: 'leave', clipId })
      if (!this.rooms.size) this.idleTimer = window.setTimeout(() => this.close(), IDLE_CLOSE_MS)
    }
  }

  send(message: Record<string, unknown>) {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(message))
  }

  private ensureOpen() {
    if (this.socket || this.retryTimer !== undefined) return
    this.state.value = 'connecting'
    const socket = new WebSocket(socketUrl(this.host))
    this.socket = socket

    socket.onopen = () => {
      this.attempts = 0
      this.state.value = 'open'
      this.send({ type: 'hello', clientId: identity.clientId, name: identity.name })
      this.rooms.forEach((_, clipId) => this.send({ type: 'join', clipId }))
    }
    socket.onmessage = (event) => {
      let message: ServerMessage
      try {
        message = JSON.parse(event.data)
      } catch {
        return
      }
      const listeners = message.clipId ? this.rooms.get(message.clipId) : undefined
      listeners?.forEach((listener) => listener(message))
    }
    socket.onclose = () => {
      if (this.socket !== socket) return
      this.socket = undefined
      if (!this.rooms.size) return
      this.state.value = 'offline'
      const delay = Math.min(1000 * 2 ** this.attempts++, MAX_RETRY_MS)
      log('host socket closed, retrying in', delay)
      this.retryTimer = window.setTimeout(() => {
        this.retryTimer = undefined
        if (this.rooms.size) this.ensureOpen()
      }, delay)
    }
  }

  private close() {
    clearTimeout(this.retryTimer)
    this.retryTimer = undefined
    const socket = this.socket
    this.socket = undefined
    socket?.close()
    connections.delete(hostKey(this.host))
  }
}

export function connect(host: HostRef) {
  const key = hostKey(host)
  let connection = connections.get(key)
  if (!connection) {
    connection = new HostConnection(host)
    connections.set(key, connection)
  }
  return connection
}
