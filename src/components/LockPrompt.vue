<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useLock } from '@/composables/useLock'

/** Asks for the folder code, then does whatever was waiting on it. */
const lock = useLock()
const code = ref('')
const wrong = ref(false)
const busy = ref(false)
const box = ref<HTMLInputElement>()

watch(
  () => lock.asking.value,
  async (asking) => {
    if (!asking) return
    code.value = ''
    wrong.value = false
    await nextTick()
    box.value?.focus()
  },
)

function close() {
  lock.asking.value = null
}

async function go() {
  if (busy.value || !code.value) return
  busy.value = true
  wrong.value = false
  try {
    const right = await lock.unlock(code.value)
    if (!right) {
      wrong.value = true
      code.value = ''
      box.value?.focus()
      return
    }
    const waiting = lock.asking.value?.then
    close()
    waiting?.()
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <Teleport to="body">
    <Transition name="fade">
      <div
        v-if="lock.asking.value"
        class="fixed inset-0 z-[80] grid place-items-center bg-black/70 backdrop-blur-sm p-4"
        @click.self="close"
        @keydown.esc="close"
      >
        <div class="gr-card w-full max-w-sm rounded-3xl p-5">
          <h2 class="mb-1 flex items-center gap-2 text-base font-black">
            <AppIcon name="folder" :size="16" class="text-[rgb(var(--accent-tint-rgb))]" />
            {{ lock.asking.value.title }}
          </h2>
          <p class="mb-4 text-xs text-stone-500">Locked folders stay out of sight until GetRekt closes again.</p>

          <input
            ref="box"
            v-model="code"
            type="password"
            autocomplete="off"
            placeholder="Your code"
            class="h-11 w-full rounded-2xl border border-white/10 bg-black/40 px-4 text-sm tracking-[0.3em] outline-none focus:border-[rgb(var(--accent-rgb)/0.6)]"
            @keydown.enter="go"
          />
          <p v-if="wrong" role="alert" class="mt-2 text-xs text-rose-300">That isn't the code. Try again.</p>

          <div class="mt-4 flex justify-end gap-2">
            <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="close">Cancel</button>
            <button type="button" class="gr-fill-soft gr-shine h-9 rounded-xl px-5 text-xs font-bold" :disabled="busy || !code" @click="go">
              Unlock
            </button>
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.fade-enter-active,
.fade-leave-active {
  transition: opacity 160ms ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
