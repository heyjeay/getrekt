import { ref } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'

/** A screenshot sitting in the screenshots folder. */
export interface ShotFile {
  path: string
  name: string
  /** Which app it's of, e.g. "TheFinals". */
  app: string
  thumbPath: string
  width: number
  height: number
  bytes: number
  takenAt: number
  /** Starred, the same as a clip. */
  starred: boolean
  /** In your feed, where friends can see it. */
  posted: boolean
  /** What friends' GetRekts ask for this one by. */
  shareId: string
  /** What it's called in the feed. Empty until something is typed; the app's name stands in. */
  title: string
  /** The line under it in the feed. Empty unless something was written. */
  caption: string
}

const shots = ref<ShotFile[]>([])
const loaded = ref(false)
let watching = false

async function refresh() {
  shots.value = await invoke<ShotFile[]>('list_screenshots').catch((e) => {
    log('listing screenshots failed', e)
    return []
  })
  loaded.value = true
}

/** Keeps the list up to date while the app is open, so a new shot shows up on its own. */
function watch() {
  if (watching) return
  watching = true
  listen('shot://saved', () => refresh()).catch((e) => log('shot listener failed', e))
}

export const shotSrc = (shot: ShotFile) => convertFileSrc(shot.path)
export const shotThumbSrc = (shot: ShotFile) => convertFileSrc(shot.thumbPath || shot.path)

export function useShots() {
  return {
    shots,
    loaded,
    refresh,
    watch,
    copy: (shot: ShotFile) => invoke('copy_screenshot', { path: shot.path }),
    reveal: (shot: ShotFile) => invoke('reveal_screenshot', { path: shot.path }),
    openFolder: () => invoke('open_screenshot_folder'),
    async remove(shot: ShotFile) {
      await invoke('delete_screenshot', { path: shot.path })
      shots.value = shots.value.filter((s) => s.path !== shot.path)
    },
    take: (kind: 'source' | 'region' | 'screen') => invoke('take_screenshot', { kind }),
    /** Names a screenshot and writes the line under it, for the feed. */
    async describe(shot: ShotFile, title: string, caption: string) {
      await invoke('describe_screenshot', { path: shot.path, title, caption })
      const mine = shots.value.find((s) => s.path === shot.path)
      // Trimmed and capped on the way in, so read back what was actually kept.
      if (mine) Object.assign(mine, { title: title.trim().slice(0, 80), caption: caption.trim().slice(0, 300) })
    },
    /** Puts a screenshot in your feed, next to your clips, or takes it back out. */
    async post(shot: ShotFile, on: boolean) {
      await invoke('post_screenshot', { path: shot.path, on })
      const mine = shots.value.find((s) => s.path === shot.path)
      if (mine) mine.posted = on
    },
    async star(shot: ShotFile, on: boolean) {
      await invoke('star_screenshot', { path: shot.path, on })
      // Changed here as well, so the grid and the viewer agree without a re-read of the folder.
      const mine = shots.value.find((s) => s.path === shot.path)
      if (mine) mine.starred = on
    },
  }
}
