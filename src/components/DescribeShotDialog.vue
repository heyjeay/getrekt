<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { shotThumbSrc, useShots, type ShotFile } from '@/composables/useShots'

/**
 * Naming a screenshot, the way a clip is named on its own page. A picture off the disk has only a
 * filename; this is where it gets something to read. Both boxes can be left empty — the app it
 * came from stands in for the title.
 */
const props = defineProps<{ shot: ShotFile }>()
const emit = defineEmits<{ close: []; done: [] }>()

const { describe } = useShots()

const title = ref(props.shot.title)
const caption = ref(props.shot.caption)
const busy = ref(false)
const error = ref('')
const first = ref<HTMLInputElement>()

async function submit() {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await describe(props.shot, title.value, caption.value)
    emit('done')
    emit('close')
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') emit('close')
}

onMounted(() => {
  window.addEventListener('keydown', onKey)
  nextTick(() => first.value?.focus())
})
onUnmounted(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="fixed inset-0 z-50 grid place-items-center bg-black/55 p-4 backdrop-blur-sm" @click.self="emit('close')">
    <form
      role="dialog"
      aria-labelledby="describe-shot-title"
      class="gr-surface w-full max-w-md rounded-3xl !bg-[rgb(var(--surface-2-rgb))] p-6"
      @submit.prevent="submit"
    >
      <div class="mb-4 flex items-start gap-3">
        <div class="gr-fill-soft grid size-10 shrink-0 place-items-center rounded-2xl">
          <AppIcon name="image" :size="18" />
        </div>
        <div class="min-w-0 flex-1">
          <h2 id="describe-shot-title" class="text-lg font-black tracking-tight">Describe this shot</h2>
          <p class="text-xs text-stone-400">What it's called in your library, and the line under it in the viewer.</p>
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

      <div class="mb-4 flex items-center gap-3 rounded-2xl bg-black/30 p-2.5">
        <img :src="shotThumbSrc(shot)" alt="" class="h-14 w-24 shrink-0 rounded-xl object-cover" />
        <div class="min-w-0 text-[11px] text-stone-500">
          <p class="truncate font-bold text-stone-300">{{ shot.app || 'Screenshot' }}</p>
          <p>{{ shot.width }}&times;{{ shot.height }} &middot; {{ new Date(shot.takenAt).toLocaleString() }}</p>
        </div>
      </div>

      <label class="mb-1.5 block text-[11px] font-bold tracking-wider text-stone-500 uppercase" for="describe-shot-name">Title</label>
      <input
        id="describe-shot-name"
        ref="first"
        v-model="title"
        :maxlength="80"
        autocomplete="off"
        :placeholder="shot.app || 'Screenshot'"
        class="gr-fill-muted h-11 w-full rounded-xl px-3.5 text-sm outline-none focus:border-[rgb(var(--accent-rgb)/0.45)]"
      />

      <label class="mt-4 mb-1.5 block text-[11px] font-bold tracking-wider text-stone-500 uppercase" for="describe-shot-caption">
        Caption
      </label>
      <textarea
        id="describe-shot-caption"
        v-model="caption"
        :maxlength="300"
        rows="3"
        placeholder="Say something about it…"
        class="gr-fill-muted w-full resize-none rounded-xl px-3.5 py-2.5 text-sm outline-none placeholder:text-stone-500 focus:border-[rgb(var(--accent-rgb)/0.45)]"
        @keydown.enter.exact.prevent="submit"
      />
      <p class="mt-2 text-[11px] text-stone-500">Both can be left empty — the game's name is used instead.</p>

      <p v-if="error" role="alert" class="mt-3 rounded-xl bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-300">{{ error }}</p>

      <div class="mt-5 flex items-center justify-end gap-2">
        <button type="button" class="gr-fill-muted h-11 rounded-xl px-4 text-sm font-bold" :disabled="busy" @click="emit('close')">
          Cancel
        </button>
        <button type="submit" class="gr-fill-soft gr-shine h-11 rounded-xl px-5 text-sm font-bold" :disabled="busy">Save</button>
      </div>
    </form>
  </div>
</template>
