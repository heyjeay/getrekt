<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import ClipCard from '@/components/ClipCard.vue'
import AppIcon, { type IconName } from '@/components/icons/AppIcon.vue'
import StorageBar from '@/components/StorageBar.vue'
import { useLibrary, thumbSrc, videoSrc, type Recording } from '@/composables/useLibrary'
import { remembered } from '@/composables/useRemembered'
import { useContextMenu, type MenuItem } from '@/composables/useContextMenu'
import { useLock } from '@/composables/useLock'
import { useNotch } from '@/composables/useNotch'
import { useShots, shotSrc, shotThumbSrc, type ShotFile } from '@/composables/useShots'
import ShotCard from '@/components/ShotCard.vue'
import MediaViewer, { type ViewerItem } from '@/components/MediaViewer.vue'
import PostShotDialog from '@/components/PostShotDialog.vue'
import { keycaps, useSettings } from '@/composables/useSettings'
import { formatClock } from '@/composables/useRecorder'
import { useSharing } from '@/composables/useSharing'
import { useQuickShare } from '@/composables/useQuickShare'

const router = useRouter()
const { recordings, loaded, refresh, remove, reveal, copy, update } = useLibrary()
const { settings } = useSettings()
const shots = useShots()
const { status: share } = useSharing()
const { shareClip } = useQuickShare()

/** Videos and screenshots are both "media"; the pills above the grid switch between them. The
 *  three choices below are picked up where they were left, rather than snapping back every time. */
const kind = remembered<'all' | 'starred' | 'videos' | 'shots'>('media.kind', 'all')
/** Which item the viewer is on, or null when it's closed. */
const viewing = ref<number | null>(null)
/** Which app's screenshots to show; empty means all of them. */
const shotApp = remembered('media.app', '')

/** The apps that have screenshots, most first, for the filter row. */
const shotApps = computed(() => {
  const counts = new Map<string, number>()
  for (const shot of shots.shots.value) counts.set(shot.app, (counts.get(shot.app) ?? 0) + 1)
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([app, count]) => ({ app, count }))
})

/** The folder a clip is filed under, which is its game's name tidied up the way the folders are. */
const appOf = (clip: Recording) =>
  (clip.source || '')
    .split('')
    .map((c) => (/[a-z0-9]/i.test(c) ? c : ' '))
    .join('')
    .split(/\s+/)
    .filter(Boolean)
    .join('-')
    .slice(0, 40)

const shownShots = computed(() => shots.shots.value.filter((shot) => !shotApp.value || shot.app === shotApp.value))

const asItem = {
  shot: (shot: ShotFile): ViewerItem => ({
    key: shot.path,
    kind: 'shot',
    src: shotSrc(shot),
    thumb: shotThumbSrc(shot),
    title: `${shot.app} · ${new Date(shot.takenAt).toLocaleString()}`,
    detail: `${shot.width}×${shot.height}`,
    starred: shot.starred,
    posted: shot.posted,
  }),
  video: (clip: Recording): ViewerItem => ({
    key: clip.id,
    kind: 'video',
    src: videoSrc(clip),
    thumb: thumbSrc(clip),
    title: clip.title,
    detail: `${clip.source} · ${clip.width}×${clip.height}`,
    durationMs: clip.durationMs,
    starred: clip.starred,
  }),
}

/** What the filmstrip walks through: whatever the open tab is showing, in the same order. */
const viewable = computed<ViewerItem[]>(() => {
  if (kind.value === 'shots') return shownShots.value.map(asItem.shot)
  if (kind.value === 'videos') return visible.value.map(asItem.video)
  return mixed.value.map((item) => (item.shot ? asItem.shot(item.shot) : asItem.video(item.clip!)))
})

function show(key: string) {
  const at = viewable.value.findIndex((item) => item.key === key)
  if (at >= 0) viewing.value = at
}

const lock = useLock()
const { notify } = useNotch()
const { open: openMenu } = useContextMenu()

/**
 * Right-clicking a game's chip, or a card, offers to put that folder behind the code. Locking and
 * unlocking both need the code, so it's asked for first when it hasn't been given yet.
 */
function folderMenu(event: MouseEvent, folder: string) {
  if (!folder) return
  const locked = lock.isLocked(folder)
  const items: MenuItem[] = [
    { label: 'Open the folder', icon: 'folder', action: () => shots.openFolder() },
    {
      label: locked ? `Unlock ${folder}` : `Lock ${folder}`,
      icon: 'star',
      apart: true,
      action: () =>
        lock.withCode(locked ? `Unlock ${folder}` : `Lock ${folder}`, () =>
          lock
            .setLocked(folder, !locked)
            .then(() => {
              shots.refresh()
              refresh()
            })
            .catch((e) => notify({ title: "That didn't work", detail: String(e), tone: 'bad' })),
        ),
    },
  ]
  if (!lock.state.value.hasCode) {
    items[1] = {
      label: 'Lock folders…',
      icon: 'star',
      apart: true,
      action: () => router.push({ name: 'settings', hash: '#locked' }),
    }
  }
  openMenu(event, items)
}

/** The same menu for a card, plus what the card's own buttons do. */
function cardMenu(event: MouseEvent, item: ViewerItem, folder: string) {
  openMenu(event, [
    { label: item.kind === 'video' ? 'Open the clip' : 'Open', icon: 'play', action: () => (item.kind === 'video' ? act(item, 'open') : show(item.key)) },
    { label: 'Copy', icon: 'stack', action: () => act(item, 'copy') },
    { label: 'Show in folder', icon: 'folder', action: () => act(item, 'reveal') },
    { label: item.starred ? 'Remove star' : 'Star', icon: 'star', action: () => setStar(item, !item.starred) },
    ...(item.kind === 'shot'
      ? [{ label: item.posted ? 'Edit your post…' : 'Post to your feed…', icon: 'upload' as const, action: () => askToPost(item) }]
      : [{ label: 'Copy a share link', icon: 'send' as const, action: () => shareClip(item.key) }]),
    ...(folder
      ? [
          {
            label: lock.isLocked(folder) ? `Unlock ${folder}` : `Lock ${folder}`,
            icon: 'folder' as const,
            apart: true,
            action: () => folderMenu(event, folder),
          },
        ]
      : []),
    { label: 'Delete', icon: 'trash', danger: true, apart: true, action: () => act(item, 'delete') },
  ])
}

/** The viewer's buttons, matched back to the thing they're for. */
async function act(item: ViewerItem, what: 'copy' | 'reveal' | 'open' | 'delete') {
  if (item.kind === 'video') {
    if (what === 'open') return router.push({ name: 'clip', params: { id: item.key } })
    if (what === 'delete') return remove(item.key)
    if (what === 'copy') return copy(item.key)
    return reveal(item.key)
  }
  const shot = shots.shots.value.find((s) => s.path === item.key)
  if (!shot) return
  if (what === 'copy') shots.copy(shot)
  if (what === 'reveal') shots.reveal(shot)
  if (what === 'delete') await shots.remove(shot)
}

/**
 * Putting a screenshot in the feed, where it sits among the clips. A title and caption are asked
 * for first, the way a clip gets them on its own page; both can be left empty.
 */
const posting = ref<ShotFile | null>(null)

function askToPost(item: ViewerItem) {
  posting.value = shots.shots.value.find((s) => s.path === item.key) ?? null
}

/** Back from the dialog: say what happened, and offer somewhere to go and look at it. */
function postedShot(shot: ShotFile, wentIn: boolean) {
  const sharing = share.value?.sharing
  notify({
    title: wentIn ? 'Posted to your feed' : 'Saved',
    // Posting only marks it shareable; friends reach it while this PC is sharing, same as a clip.
    detail: wentIn && !sharing ? 'Turn on sharing in Settings so friends can see it' : shot.title || shot.app || shot.name,
    icon: wentIn ? 'upload' : 'check',
    action: wentIn ? () => router.push(sharing ? { name: 'feed' } : { name: 'settings', hash: '#sharing' }) : undefined,
  })
}

/** The star, from the viewer or from a card. */
function setStar(item: ViewerItem, on: boolean) {
  if (item.kind === 'video') return update(item.key, { starred: on })
  const shot = shots.shots.value.find((s) => s.path === item.key)
  return shot && shots.star(shot, on)
}


type Filter = 'all' | 'games' | 'desktop' | 'posted'
const filter = remembered<Filter>('media.filter', 'all')

const tests: Record<Filter, (r: Recording) => boolean> = {
  all: () => true,
  games: (r) => r.isGame,
  desktop: (r) => !r.isGame,
  posted: (r) => r.posted,
}

const filters = computed(() =>
  (
    [
      { id: 'all', label: 'All', icon: 'clips' },
      { id: 'games', label: 'Games', icon: 'gamepad' },
      { id: 'desktop', label: 'Desktop', icon: 'monitor' },
      { id: 'posted', label: 'Posted', icon: 'upload' },
    ] as { id: Filter; label: string; icon: IconName }[]
  ).map((f) => ({ ...f, count: recordings.value.filter(tests[f.id]).length })),
)

const visible = computed(() => recordings.value.filter(tests[filter.value]))
const totalTime = computed(() => formatClock(recordings.value.reduce((sum, r) => sum + r.durationMs, 0), true))
/** Everything, newest first, whatever it is. */
const everything = computed(() =>
  [
    ...recordings.value.map((clip) => ({ at: clip.createdAt, clip, shot: null as ShotFile | null })),
    ...shots.shots.value.map((shot) => ({ at: shot.takenAt, clip: null as Recording | null, shot })),
  ].sort((a, b) => b.at - a.at),
)

/** The starred ones of both kinds, which is its own pill. */
const starred = computed(() => everything.value.filter((item) => (item.clip ? item.clip.starred : item.shot?.starred)))

/** What the All and Starred grids show. */
const mixed = computed(() => (kind.value === 'starred' ? starred.value : everything.value))

/** Nothing at all yet: no clips and no screenshots, so the "press Record" page is the right one. */
const empty = computed(() => !recordings.value.length && !shots.shots.value.length)
const shotsSize = computed(() => shots.shots.value.reduce((sum, s) => sum + s.bytes, 0))

function formatSize(bytes: number) {
  const mb = bytes / 1024 / 1024
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`
}
/**
 * Deleting from the viewer, or a pill that hides what's open, shortens the list underneath it.
 * The viewer then shows whatever took its place, or closes when there's nothing left.
 */
watch([viewable, viewing], ([list, at]) => {
  if (at === null) return
  if (!list.length) viewing.value = null
  else if (at >= list.length) viewing.value = list.length - 1
})

/**
 * Picking up where you left off is only worth it if there's still something there. A starred pill
 * with nothing starred, or a game whose screenshots have all gone, would open on an empty page and
 * look broken, so those quietly fall back to All once both lists have loaded.
 */
let checked = false
watch(
  [loaded, shots.loaded],
  ([clips, pictures]) => {
    if (checked || !clips || !pictures) return
    checked = true
    const empty =
      (kind.value === 'starred' && !starred.value.length) ||
      (kind.value === 'shots' && !shots.shots.value.length) ||
      (kind.value === 'videos' && !recordings.value.length)
    if (empty) kind.value = 'all'
    if (shotApp.value && !shotApps.value.some((one) => one.app === shotApp.value)) shotApp.value = ''
    if (filter.value !== 'all' && !visible.value.length) filter.value = 'all'
  },
  { immediate: true },
)

onMounted(() => {
  shots.refresh()
  shots.watch()
})

</script>

<template>
  <section class="h-full overflow-y-auto px-3 py-4 sm:px-6 sm:py-6 lg:px-8 lg:py-7">
    <template v-if="!empty">
      <header class="mb-4 flex flex-wrap items-end justify-between gap-3 px-1 sm:mb-6">
        <div>
          <p class="gr-label mb-1">Library</p>
          <h1 class="flex items-baseline gap-3 text-2xl font-black tracking-tight sm:text-3xl">
            Media
            <span v-if="kind === 'videos'" class="text-sm font-bold tracking-normal text-stone-500">
              {{ recordings.length }} · {{ totalTime }}
            </span>
            <span v-else-if="kind === 'shots'" class="text-sm font-bold tracking-normal text-stone-500">
              {{ shots.shots.value.length }} · {{ formatSize(shotsSize) }}
            </span>
            <span v-else-if="kind === 'starred'" class="text-sm font-bold tracking-normal text-stone-500">{{ starred.length }} starred</span>
            <span v-else class="text-sm font-bold tracking-normal text-stone-500">{{ everything.length }} items</span>
          </h1>

          <!-- Videos or screenshots. -->
          <div role="tablist" aria-label="Kind of media" class="mt-3 flex w-fit gap-1 rounded-2xl border border-white/[0.06] bg-black/25 p-1">
            <button
              v-for="tab in [
                { id: 'all' as const, label: 'All', icon: 'stack' as IconName, count: everything.length },
                { id: 'starred' as const, label: 'Starred', icon: 'star' as IconName, count: starred.length },
                { id: 'videos' as const, label: 'Videos', icon: 'clips' as IconName, count: recordings.length },
                { id: 'shots' as const, label: 'Screenshots', icon: 'image' as IconName, count: shots.shots.value.length },
              ]"
              :key="tab.id"
              type="button"
              role="tab"
              :aria-selected="kind === tab.id"
              class="flex items-center gap-1.5 rounded-xl px-3 py-1.5 text-xs font-bold transition-all"
              :class="kind === tab.id ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
              @click="kind = tab.id"
            >
              <AppIcon :name="tab.icon" :size="13" :stroke="2.2" />
              {{ tab.label }}
              <span class="text-[10px] opacity-60">{{ tab.count }}</span>
            </button>
          </div>
        </div>

        <div
          v-if="kind === 'videos'"
          role="tablist"
          aria-label="Filter clips"
          class="flex gap-1 rounded-2xl border border-white/[0.06] bg-black/25 p-1"
        >
          <button
            v-for="f in filters"
            :key="f.id"
            type="button"
            role="tab"
            :aria-selected="filter === f.id"
            :title="f.label"
            class="flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs font-bold transition-all sm:px-3"
            :class="filter === f.id ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
            @click="filter = f.id"
          >
            <AppIcon :name="f.icon" :size="13" :stroke="2.2" />
            <span class="hidden sm:inline">{{ f.label }}</span>
            <span class="text-[10px] opacity-60">{{ f.count }}</span>
          </button>
        </div>
      </header>

      <!-- What the clips cost on disk, next to what's left on the drive. -->
      <StorageBar v-if="kind !== 'shots'" compact class="mb-4 max-w-md px-1 sm:mb-6" />

      <!-- One pill per app that has screenshots, so a game's shots can be picked out at a glance. -->
      <div v-if="kind === 'shots' && shotApps.length > 1" role="tablist" aria-label="Filter by app" class="mb-3 flex flex-wrap gap-1 px-1">
        <button
          v-for="choice in [{ app: '', count: shots.shots.value.length }, ...shotApps]"
          :key="choice.app || 'all'"
          type="button"
          role="tab"
          :aria-selected="shotApp === choice.app"
          class="flex items-center gap-1.5 rounded-xl border border-white/[0.06] px-3 py-1.5 text-xs font-bold transition-all"
          :class="shotApp === choice.app ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
          @click="shotApp = choice.app"
          @contextmenu="folderMenu($event, choice.app)"
        >
          {{ choice.app || 'Everything' }}
          <span class="text-[10px] opacity-60">{{ choice.count }}</span>
        </button>
      </div>

      <div v-if="kind === 'shots'" class="mb-4 flex flex-wrap items-center gap-2 px-1 sm:mb-6">
        <button type="button" class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold" @click="shots.take('region')">
          <AppIcon name="image" :size="13" class="mr-1 inline" />
          Grab an area
        </button>
        <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="shots.openFolder()">Open folder</button>
        <p class="text-[11px] text-stone-500">
          Or press
          <template v-for="(cap, i) in keycaps(settings.hotkeys.shot || 'PrintScreen')" :key="`s${i}`">
            <span v-if="i" class="text-stone-500">+</span>
            <kbd class="mx-0.5 rounded-md border border-white/10 border-b-white/20 bg-black/40 px-1.5 py-0.5 text-[10px] font-bold text-white">
              {{ cap }}
            </kbd>
          </template>
          while you play.
        </p>
      </div>

      <TransitionGroup
        v-if="kind === 'all' || kind === 'starred'"
        tag="div"
        name="grid"
        class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
      >
        <p v-if="kind === 'starred' && !starred.length" class="col-span-full py-16 text-center text-sm text-stone-500">
          Nothing starred yet. Open a clip or a screenshot and press S.
        </p>
        <template v-for="item in mixed" :key="item.clip ? item.clip.id : item.shot!.path">
          <ClipCard
            v-if="item.clip"
            :clip="item.clip"
            :thumb-url="thumbSrc(item.clip)"
            @contextmenu="cardMenu($event, asItem.video(item.clip!), appOf(item.clip!))"
            @open="show(item.clip!.id)"
            @share="shareClip(item.clip!.id)"
            @reveal="reveal(item.clip!.id)"
            @delete="remove(item.clip!.id)"
          />
          <ShotCard
            v-else-if="item.shot"
            :shot="item.shot"
            :thumb-url="shotThumbSrc(item.shot)"
            @contextmenu="cardMenu($event, asItem.shot(item.shot!), item.shot!.app)"
            @open="show(item.shot!.path)"
            @copy="shots.copy(item.shot!)"
            @reveal="shots.reveal(item.shot!)"
            @delete="shots.remove(item.shot!)"
          />
        </template>
      </TransitionGroup>

      <TransitionGroup
        v-else-if="kind === 'shots'"
        tag="div"
        name="grid"
        class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
      >
        <ShotCard
          v-for="shot in shownShots"
          :key="shot.path"
          :shot="shot"
          :thumb-url="shotThumbSrc(shot)"
          @contextmenu="cardMenu($event, asItem.shot(shot), shot.app)"
          @open="show(shot.path)"
          @copy="shots.copy(shot)"
          @reveal="shots.reveal(shot)"
          @delete="shots.remove(shot)"
        />
        <p v-if="!shownShots.length" class="col-span-full py-16 text-center text-sm text-stone-500">
          {{ shots.shots.value.length ? `Nothing from ${shotApp} yet.` : 'No screenshots yet. Press Print Screen while you play.' }}
        </p>
      </TransitionGroup>

      <TransitionGroup
        v-else-if="visible.length"
        tag="div"
        name="grid"
        class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
      >
        <ClipCard
          v-for="clip in visible"
          :key="clip.id"
          :clip="clip"
          :thumb-url="thumbSrc(clip)"
          @contextmenu="cardMenu($event, asItem.video(clip), appOf(clip))"
          @open="show(clip.id)"
          @share="shareClip(clip.id)"
          @reveal="reveal(clip.id)"
          @delete="remove(clip.id)"
        />
      </TransitionGroup>

      <p v-else class="py-16 text-center text-sm text-stone-500">Nothing here yet.</p>

      <!-- Out to the body: the header sits above this page, and the viewer belongs over the lot. -->
      <Teleport to="body">
        <Transition name="viewer">
          <MediaViewer
            v-if="viewing !== null && viewable[viewing]"
            :items="viewable"
            :index="viewing"
            :invert-scroll="settings.invertScroll"
            @update:index="viewing = $event"
            @close="viewing = null"
            @copy="act($event, 'copy')"
            @reveal="act($event, 'reveal')"
            @delete="act($event, 'delete')"
            @star="setStar"
            @post="askToPost"
            @share="shareClip($event.key)"
            @open="act($event, 'open')"
          />
        </Transition>
      </Teleport>

      <Teleport to="body">
        <PostShotDialog v-if="posting" :key="posting.path" :shot="posting" @close="posting = null" @done="postedShot(posting!, $event)" />
      </Teleport>
    </template>

    <div v-else-if="loaded" class="grid h-full place-items-center">
      <div class="gr-surface mx-3 max-w-sm rounded-3xl px-8 py-9 text-center">
        <div class="gr-fill-soft gr-shine mx-auto mb-5 grid size-16 place-items-center rounded-full">
          <span class="size-6 rounded-full bg-rec shadow-[0_0_20px_rgba(246,61,52,0.6)]" />
        </div>
        <h1 class="mb-2 text-2xl font-black tracking-tight">No clips yet</h1>
        <p class="text-sm text-stone-400">
          Hit <strong class="text-white">Record</strong> or press
          <template v-for="(cap, i) in keycaps(settings.hotkeys.record)" :key="i">
            <span v-if="i" class="text-stone-500">+</span>
            <kbd class="mx-0.5 rounded-md border border-white/10 border-b-white/20 bg-black/40 px-1.5 py-0.5 text-xs font-bold text-white">
              {{ cap }}
            </kbd>
          </template>
          from anywhere, even mid-game. Missed a moment? Press
          <template v-for="(cap, i) in keycaps(settings.hotkeys.replay)" :key="`r${i}`">
            <span v-if="i" class="text-stone-500">+</span>
            <kbd class="mx-0.5 rounded-md border border-white/10 border-b-white/20 bg-black/40 px-1.5 py-0.5 text-xs font-bold text-white">{{ cap }}</kbd>
          </template>
          to reclip the last {{ settings.replaySeconds }}s.
        </p>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* The viewer comes up rather than appearing all at once. */
.viewer-enter-active,
.viewer-leave-active {
  transition:
    opacity 180ms ease,
    transform 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.viewer-enter-from,
.viewer-leave-to {
  opacity: 0;
  transform: scale(0.985);
}

@media (prefers-reduced-motion: reduce) {
  .viewer-enter-from,
  .viewer-leave-to {
    transform: none;
  }
}

.grid-enter-active,
.grid-leave-active {
  transition:
    opacity 220ms ease,
    transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
}
.grid-enter-from,
.grid-leave-to {
  opacity: 0;
  transform: scale(0.96);
}
.grid-move {
  transition: transform 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
</style>
