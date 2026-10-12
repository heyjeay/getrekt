<script setup lang="ts">
import { computed, onMounted, onUnmounted } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { useFriends } from '@/composables/useFriends'
import { useFriendStatus, panelOpen } from '@/composables/useFriendStatus'

/** Opens the friends panel, and says how many of them are about without opening anything. */
const { friends } = useFriends()
const { status, watch } = useFriendStatus()
let stopWatching: (() => void) | undefined

const online = computed(() => friends.value.filter((friend) => status.value[friend.id]?.state === 'online').length)
const playing = computed(() => friends.value.some((friend) => status.value[friend.id]?.recording))

// Kept fresh even while the panel is shut, so the count is right the moment you look at it.
onMounted(() => (stopWatching = watch()))
onUnmounted(() => stopWatching?.())
</script>

<template>
  <button
    type="button"
    class="relative flex h-9 w-9 shrink-0 items-center justify-center gap-1.5 rounded-xl text-xs font-bold transition-all active:scale-95 sm:h-11 sm:w-11 sm:rounded-[14px]"
    :class="[
      panelOpen ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-300 hover:text-white',
      // Only widens when there's a number to put beside the icon.
      online ? 'lg:w-auto lg:px-3' : '',
    ]"
    :title="online ? `${online} of ${friends.length} friends online` : 'Friends'"
    :aria-expanded="panelOpen"
    aria-label="Friends"
    @click="panelOpen = !panelOpen"
  >
    <AppIcon name="users" :size="18" :stroke="2.2" />
    <span v-if="online" class="tabular-nums" :class="playing ? 'text-rec' : 'text-go'">{{ online }}</span>
  </button>
</template>
