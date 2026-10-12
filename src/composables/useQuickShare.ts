import { ref } from 'vue'
import { useSharing } from './useSharing'
import { useLibrary } from './useLibrary'
import { useNotch } from './useNotch'
import { log } from '@/config'

/**
 * One click to hand somebody a clip.
 *
 * Nothing is uploaded: the link points at this PC, and whoever opens it watches the file straight
 * off this disk while GetRekt is running. That is the whole model, so the link is worth nothing
 * once the PC is off, and taking the clip back out of your feed stops it working again.
 *
 * Three things have to be true for the link to work, and the button sorts out all of them rather
 * than failing and leaving the user to guess: sharing has to be on, the clip has to be marked
 * shareable, and there has to be an address to point at.
 */

/** How long to wait for the internet link after turning sharing on. It takes a few seconds. */
const LINK_TIMEOUT_MS = 30_000

const busy = ref('')

export function useQuickShare() {
  const { status, bestInvite, setSharing } = useSharing()
  const { get, update } = useLibrary()
  const { notify } = useNotch()

  /** Waits for an address to appear, since one is no use before the tunnel is up. */
  async function waitForAnAddress() {
    for (let waited = 0; waited < LINK_TIMEOUT_MS && !bestInvite.value; waited += 500) {
      await new Promise((done) => window.setTimeout(done, 500))
    }
    return bestInvite.value
  }

  /**
   * Copies a link to this clip, turning on whatever it needs along the way. Returns the link, or
   * nothing if it couldn't be made — the reason is already on the notch by then.
   */
  async function shareClip(id: string): Promise<string | null> {
    if (busy.value) return null
    busy.value = id
    try {
      if (!status.value?.sharing) {
        notify({ title: 'Turning sharing on…', detail: 'Your PC has to be reachable for a link to work', icon: 'upload' })
        await setSharing(true)
      }
      const invite = bestInvite.value ?? (await waitForAnAddress())
      if (!invite) {
        notify({
          title: "Couldn't make a link",
          detail: 'Your PC has no address yet. Check Sharing in Settings.',
          tone: 'bad',
        })
        return null
      }

      // Only clips marked shareable are served to anyone but this PC, so the link needs this.
      const clip = await get(id)
      const alreadyOut = clip.posted
      if (!alreadyOut) await update(id, { posted: true })

      // The watch page reads the clip out of the hash, which never leaves the browser.
      const link = `${invite}#/clip/${encodeURIComponent(id)}`
      await navigator.clipboard.writeText(link)
      notify({
        title: 'Link copied',
        detail: alreadyOut
          ? 'Paste it to anyone — they watch it from your PC'
          : "Posted, and the link is on your clipboard. It stops working if you take it out of your feed",
        icon: 'check',
      })
      return link
    } catch (error) {
      log('quick share failed', id, error)
      notify({ title: "Couldn't share that", detail: String(error), tone: 'bad' })
      return null
    } finally {
      busy.value = ''
    }
  }

  return { shareClip, busy }
}
