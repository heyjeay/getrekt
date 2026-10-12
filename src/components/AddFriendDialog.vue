<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useFriends } from '@/composables/useFriends'
import { useFriendRequests } from '@/composables/useFriendRequests'
import { useSharing } from '@/composables/useSharing'

/**
 * Adding somebody by the name they go by, like Jeay#1123.
 *
 * A name only leads as far as their PC — never to the key that opens their clips — so this is a
 * knock on the door: they see who it is and say yes. An invite link still works and is instant,
 * which is the way to do it when somebody's PC is off.
 */
const emit = defineEmits<{ close: []; added: [name: string] }>()
const { add } = useFriends()
const { ask, myHandle, loadHandle } = useFriendRequests()
const { status: share, setSharing } = useSharing()

const typed = ref('')
const error = ref('')
/** Set once a knock is away: who it went to, and whether anybody was in to take it. */
const asked = ref<{ handle: string; delivered: boolean } | null>(null)
/**
 * Saying yes means their PC reaching ours, so a knock carries our own address and there has to be
 * one to carry. Sharing starts off, so this is the first thing a new install runs into; rather
 * than a dead end, the error offers to turn it on and send the knock straight after.
 */
const needsSharing = ref(false)
const turningOn = ref(false)
const busy = ref(false)
const copied = ref(false)
const input = ref<HTMLInputElement>()

/** A link is unmistakable; anything else is treated as a name. */
const looksLikeLink = computed(() => /^https?:\/\//i.test(typed.value.trim()))

async function submit() {
  const entered = typed.value.trim()
  if (!entered || busy.value) return
  busy.value = true
  error.value = ''
  needsSharing.value = false
  try {
    if (looksLikeLink.value) {
      const friend = await add(entered)
      emit('added', friend.name)
      emit('close')
      return
    }
    asked.value = await ask(entered)
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
    // The one failure the dialog can do something about itself.
    needsSharing.value = /turn on sharing/i.test(error.value) && !share.value?.sharing
  } finally {
    busy.value = false
  }
}

/** Turns sharing on and knocks again, so the whole thing is one more click rather than a detour. */
async function shareAndSend() {
  if (turningOn.value) return
  turningOn.value = true
  try {
    await setSharing(true)
    // The address only exists once the link is up; the knock is refused without one.
    for (let waited = 0; waited < 30_000 && !share.value?.publicUrl && !share.value?.durableUrl; waited += 500) {
      await new Promise((done) => window.setTimeout(done, 500))
    }
    needsSharing.value = false
    await submit()
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    turningOn.value = false
  }
}

async function copyMine() {
  await navigator.clipboard.writeText(myHandle.value).catch(() => {})
  copied.value = true
  window.setTimeout(() => (copied.value = false), 1600)
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') emit('close')
}

onMounted(async () => {
  window.addEventListener('keydown', onKey)
  loadHandle()
  await nextTick()
  input.value?.focus()
})
onUnmounted(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="fixed inset-0 z-50 grid place-items-center bg-black/55 p-4 backdrop-blur-sm" @click.self="emit('close')">
    <form
      role="dialog"
      aria-labelledby="add-friend-title"
      class="gr-surface w-full max-w-md rounded-3xl !bg-[rgb(var(--surface-2-rgb))] p-6"
      @submit.prevent="submit"
    >
      <div class="mb-4 flex items-start gap-3">
        <div class="gr-fill-soft grid size-10 shrink-0 place-items-center rounded-2xl">
          <AppIcon name="users" :size="18" />
        </div>
        <div class="min-w-0 flex-1">
          <h2 id="add-friend-title" class="text-lg font-black tracking-tight">Add a friend</h2>
          <p class="text-xs text-stone-400">
            Type the name they go by. They'll get a request to accept, and then their clips stream straight from their PC into your
            Feed.
          </p>
        </div>
        <button
          type="button"
          aria-label="Close"
          class="grid size-8 place-items-center rounded-xl text-stone-400 hover:bg-white/10 hover:text-white"
          @click="emit('close')"
        >
          <AppIcon name="close" :size="15" />
        </button>
      </div>

      <!-- Sent: nothing more to do until they answer. -->
      <template v-if="asked">
        <div class="rounded-2xl p-4 text-center" :class="asked.delivered ? 'bg-go/10' : 'bg-white/[0.04]'">
          <AppIcon :name="asked.delivered ? 'check' : 'clock'" :size="20" class="mx-auto mb-2" :class="asked.delivered ? 'text-go' : 'text-stone-400'" />
          <p class="text-sm font-bold">Asked {{ asked.handle }}</p>
          <p class="mt-1 text-xs text-stone-400">
            <template v-if="asked.delivered">
              They'll see it in their friends list. As soon as they say yes, their clips turn up in your Feed.
            </template>
            <template v-else>
              Their PC is off, so it's waiting for them in the directory. They'll see it the next time they open GetRekt,
              and you'll get their clips whenever they say yes — you don't both have to be on at once.
            </template>
          </p>
        </div>
        <div class="mt-5 flex justify-end">
          <button type="button" class="gr-fill-soft gr-shine h-10 rounded-xl px-5 text-xs font-bold" @click="emit('close')">Done</button>
        </div>
      </template>

      <template v-else>
        <input
          ref="input"
          v-model="typed"
          spellcheck="false"
          autocomplete="off"
          placeholder="Jeay#1123"
          aria-label="Their name, or an invite link"
          class="gr-fill-muted h-11 w-full rounded-xl px-3.5 text-sm outline-none focus:border-[rgb(var(--accent-rgb)/0.45)]"
          :class="looksLikeLink ? 'font-mono text-xs' : ''"
        />
        <p class="mt-2 text-[11px] text-stone-500">
          An invite link works too, and skips the asking — paste one in here if they've sent you theirs.
        </p>
        <div v-if="error" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-300">
          {{ error }}
          <button
            v-if="needsSharing"
            type="button"
            class="mt-2 block w-full rounded-lg bg-white/10 py-2 font-bold text-white transition hover:bg-white/20 disabled:opacity-60"
            :disabled="turningOn"
            @click="shareAndSend"
          >
            {{ turningOn ? 'Turning it on…' : 'Turn on sharing and send' }}
          </button>
        </div>

        <!-- So there's something to give back when somebody asks for yours. -->
        <div v-if="myHandle" class="mt-4 flex items-center gap-2 rounded-2xl bg-white/[0.04] px-3.5 py-2.5">
          <span class="text-[11px] text-stone-500">You're</span>
          <span class="flex-1 truncate text-sm font-bold">{{ myHandle }}</span>
          <button
            type="button"
            class="gr-fill-muted h-8 rounded-lg px-3 text-[11px] font-bold"
            :title="`Copy ${myHandle}`"
            @click="copyMine"
          >
            {{ copied ? 'Copied' : 'Copy' }}
          </button>
        </div>

        <div class="mt-5 flex justify-end gap-2">
          <button type="button" class="gr-fill-muted h-10 rounded-xl px-4 text-xs font-bold" @click="emit('close')">Cancel</button>
          <button
            type="submit"
            :disabled="!typed.trim() || busy"
            class="gr-fill-soft gr-shine flex h-10 items-center gap-2 rounded-xl px-4 text-xs font-bold disabled:opacity-50"
          >
            <AppIcon v-if="busy" name="refresh" :size="14" class="animate-spin" />
            {{ busy ? 'Reaching their PC…' : looksLikeLink ? 'Add friend' : 'Send request' }}
          </button>
        </div>
      </template>
    </form>
  </div>
</template>
