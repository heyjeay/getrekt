<script setup lang="ts">
defineProps<{ modelValue: boolean; label: string }>()
defineEmits<{ 'update:modelValue': [value: boolean] }>()
</script>

<template>
  <button
    type="button"
    role="switch"
    :aria-checked="modelValue"
    :aria-label="label"
    class="relative h-6 w-11 shrink-0 rounded-full border border-white/10 transition-colors duration-200 focus-visible:ring-2 focus-visible:ring-white/60 focus-visible:outline-none"
    :class="modelValue ? 'bg-[rgb(var(--accent-rgb))]' : 'bg-white/10'"
    @click="$emit('update:modelValue', !modelValue)"
  >
    <span
      class="absolute top-0.5 left-0.5 size-[18px] rounded-full bg-white shadow transition-transform duration-200"
      :class="{ 'translate-x-5': modelValue }"
    />
  </button>
</template>
