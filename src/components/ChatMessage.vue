<script setup lang="ts">
import UserAvatar from './UserAvatar.vue'
import { formatTime, type Reply } from '@/composables/useSocial'

defineProps<{ reply: Reply & { self: boolean } }>()
</script>

<template>
  <div v-if="reply.self" class="flex flex-col items-end">
    <div class="mb-1.5 flex items-baseline gap-2 pr-1">
      <time class="text-[10px] text-stone-500">{{ formatTime(reply.sentAt) }}</time>
      <span class="text-[13px] font-bold">You</span>
    </div>
    <p class="gr-fill-soft max-w-[85%] rounded-2xl rounded-tr-md px-3.5 py-2.5 text-sm leading-5 break-words whitespace-pre-line select-text">
      {{ reply.body }}
    </p>
  </div>

  <div v-else class="flex gap-3">
    <UserAvatar :name="reply.author" :size="36" />
    <div class="min-w-0 flex-1">
      <div class="mb-1.5 flex items-baseline gap-2">
        <span class="truncate text-[13px] font-bold">{{ reply.author }}</span>
        <span
          v-if="reply.isHost"
          class="shrink-0 rounded-full bg-[rgb(var(--accent-rgb)/0.15)] px-1.5 py-px text-[9px] font-black tracking-wider text-[rgb(var(--accent-tint-rgb))] uppercase"
        >
          Creator
        </span>
        <time class="shrink-0 text-[10px] text-stone-500">{{ formatTime(reply.sentAt) }}</time>
      </div>
      <p
        class="gr-card inline-block max-w-[92%] rounded-2xl rounded-tl-md px-3.5 py-2.5 text-sm leading-5 break-words whitespace-pre-line text-stone-200 select-text"
      >
        {{ reply.body }}
      </p>
    </div>
  </div>
</template>
