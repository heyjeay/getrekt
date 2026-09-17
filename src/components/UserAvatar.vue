<script setup lang="ts">
import { computed } from 'vue'

const props = withDefaults(defineProps<{ name: string; src?: string; size?: number }>(), { size: 48 })

// One hue per name, as a muted field with a light monogram, so avatars sit in the dark UI
// instead of shouting over it. The same person always gets the same colour.
const style = computed(() => {
  const hue = [...props.name].reduce((acc, c) => (acc * 31 + c.charCodeAt(0)) % 360, 17)
  return {
    width: `${props.size}px`,
    height: `${props.size}px`,
    fontSize: `${props.size * 0.36}px`,
    background: `hsla(${hue}, 45%, 30%, 0.9)`,
    color: `hsl(${hue}, 72%, 80%)`,
  }
})
</script>

<template>
  <div
    class="grid shrink-0 place-items-center overflow-hidden rounded-xl border border-white/10 font-black"
    :style="style"
  >
    <img v-if="src" :src="src" :alt="name" class="size-full object-cover" />
    <span v-else>{{ name.charAt(0).toUpperCase() }}</span>
  </div>
</template>
