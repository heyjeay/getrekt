<script setup lang="ts" generic="T extends string | number">
import { computed, nextTick, onUnmounted, ref, useId } from 'vue'
import AppIcon from './icons/AppIcon.vue'

export interface SelectOption<V> {
  value: V
  label: string
  /** Smaller text beside the label, e.g. a download size. */
  hint?: string
}

/**
 * The app's dropdown, in place of the native <select> (whose open list is a grey Windows menu
 * that can't be styled). The list is teleported to <body> so scrolling panels can't clip it.
 */
const props = withDefaults(
  defineProps<{
    modelValue: T
    options: SelectOption<T>[]
    label: string
    size?: 'sm' | 'md'
    disabled?: boolean
    /** Shown until something is picked (when `modelValue` matches no option). */
    placeholder?: string
  }>(),
  { size: 'md', disabled: false },
)
const emit = defineEmits<{ 'update:modelValue': [value: T] }>()

const id = useId()
const trigger = ref<HTMLButtonElement>()
const list = ref<HTMLElement>()
const open = ref(false)
const highlighted = ref(0)
const place = ref({ left: 0, top: 0, width: 0, maxHeight: 288, up: false })

const selected = computed(() => props.options.find((o) => o.value === props.modelValue))

const MARGIN = 8
const MAX_HEIGHT = 288

function position() {
  const rect = trigger.value?.getBoundingClientRect()
  if (!rect) return
  const below = window.innerHeight - rect.bottom - MARGIN
  const above = rect.top - MARGIN
  // Opens upward only when there's clearly more room above (e.g. a control near the window's bottom).
  const up = below < Math.min(MAX_HEIGHT, props.options.length * 36 + 8) && above > below
  place.value = {
    left: rect.left,
    top: up ? rect.top - 6 : rect.bottom + 6,
    width: Math.max(rect.width, 160),
    maxHeight: Math.min(MAX_HEIGHT, (up ? above : below) - 6),
    up,
  }
}

function show() {
  if (props.disabled || !props.options.length) return
  position()
  highlighted.value = Math.max(0, props.options.findIndex((o) => o.value === props.modelValue))
  open.value = true
  document.addEventListener('pointerdown', onOutside, true)
  window.addEventListener('resize', close)
  window.addEventListener('scroll', onScroll, true)
  nextTick(() => list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }))
}

function close() {
  if (!open.value) return
  open.value = false
  document.removeEventListener('pointerdown', onOutside, true)
  window.removeEventListener('resize', close)
  window.removeEventListener('scroll', onScroll, true)
}

function choose(index: number) {
  const option = props.options[index]
  if (option && option.value !== props.modelValue) emit('update:modelValue', option.value)
  close()
  trigger.value?.focus()
}

function onOutside(event: PointerEvent) {
  const target = event.target as Node
  if (!trigger.value?.contains(target) && !list.value?.contains(target)) close()
}

/** The list is fixed-positioned, so it would drift from its button if the page scrolled under it. */
function onScroll(event: Event) {
  if (!list.value?.contains(event.target as Node)) close()
}

function move(by: number) {
  const count = props.options.length
  highlighted.value = (highlighted.value + by + count) % count
  nextTick(() => list.value?.children[highlighted.value]?.scrollIntoView({ block: 'nearest' }))
}

function onKey(event: KeyboardEvent) {
  if (!open.value) {
    if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(event.key)) {
      event.preventDefault()
      show()
    }
    return
  }
  switch (event.key) {
    case 'ArrowDown':
      event.preventDefault()
      move(1)
      break
    case 'ArrowUp':
      event.preventDefault()
      move(-1)
      break
    case 'Home':
      event.preventDefault()
      move(-highlighted.value)
      break
    case 'End':
      event.preventDefault()
      move(props.options.length - 1 - highlighted.value)
      break
    case 'Enter':
    case ' ':
      event.preventDefault()
      choose(highlighted.value)
      break
    case 'Escape':
      event.preventDefault()
      event.stopPropagation()
      close()
      break
    case 'Tab':
      close()
      break
  }
}

onUnmounted(close)
</script>

<template>
  <div class="relative min-w-0">
    <button
      ref="trigger"
      type="button"
      class="trigger"
      :class="[size === 'sm' ? 'h-8 rounded-lg px-2.5 text-xs' : 'h-10 rounded-xl px-3 text-sm', { 'border-white/20': open }]"
      :disabled="disabled"
      :aria-label="label"
      aria-haspopup="listbox"
      :aria-expanded="open"
      :aria-controls="open ? `${id}-list` : undefined"
      :aria-activedescendant="open ? `${id}-${highlighted}` : undefined"
      @click="open ? close() : show()"
      @keydown="onKey"
    >
      <span class="min-w-0 flex-1 truncate text-left" :class="{ 'font-semibold text-stone-500': !selected }">{{ selected?.label ?? placeholder ?? '—' }}</span>
      <AppIcon name="chevron" :size="14" class="shrink-0 text-stone-400 transition-transform duration-150" :class="{ 'rotate-180': open }" />
    </button>

    <Teleport to="body">
      <Transition name="menu">
        <ul
          v-if="open"
          :id="`${id}-list`"
          ref="list"
          role="listbox"
          :aria-label="label"
          class="menu"
          :class="{ 'menu-up': place.up }"
          :style="{
            left: `${place.left}px`,
            top: `${place.top}px`,
            minWidth: `${place.width}px`,
            maxHeight: `${place.maxHeight}px`,
          }"
        >
          <li
            v-for="(option, i) in options"
            :id="`${id}-${i}`"
            :key="String(option.value)"
            role="option"
            :aria-selected="option.value === modelValue"
            class="item"
            :class="{ 'bg-white/[0.07] text-white': i === highlighted, 'text-white': option.value === modelValue }"
            @pointerenter="highlighted = i"
            @click="choose(i)"
          >
            <span class="min-w-0 flex-1 truncate">{{ option.label }}</span>
            <span v-if="option.hint" class="shrink-0 text-[11px] text-stone-500">{{ option.hint }}</span>
            <AppIcon v-if="option.value === modelValue" name="check" :size="14" class="shrink-0 text-[rgb(var(--accent-tint-rgb))]" />
            <span v-else class="w-3.5 shrink-0" />
          </li>
        </ul>
      </Transition>
    </Teleport>
  </div>
</template>

<style scoped>
@reference '../style.css';

.trigger {
  @apply flex w-full items-center gap-2 border border-white/[0.08] bg-black/30 font-bold text-stone-100 outline-none transition-colors hover:border-white/15 focus-visible:border-white/25 disabled:cursor-not-allowed disabled:opacity-50;
}
.menu {
  @apply fixed z-[100] overflow-y-auto rounded-xl border border-white/[0.08] bg-[rgb(var(--surface-2-rgb))] p-1 shadow-[0_16px_48px_-12px_rgba(0,0,0,0.85)];
}
/* Anchored by its bottom edge when it opens upward. */
.menu-up {
  transform: translateY(-100%);
}
.item {
  @apply flex cursor-pointer items-center gap-2 rounded-lg px-3 py-2 text-sm text-stone-300 select-none;
}
.menu-enter-active,
.menu-leave-active {
  transition: opacity 120ms ease;
}
.menu-enter-from,
.menu-leave-to {
  opacity: 0;
}
</style>
