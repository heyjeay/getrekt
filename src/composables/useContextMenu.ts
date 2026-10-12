import { ref } from 'vue'
import type { IconName } from '@/components/icons/AppIcon.vue'

/** One line in a right-click menu. */
export interface MenuItem {
  label: string
  icon?: IconName
  /** Set apart from the rest, for deleting. */
  danger?: boolean
  /** A line on its own above this one. */
  apart?: boolean
  action: () => void
}

/** Where the menu is and what's in it; null when nothing is open. */
const menu = ref<{ x: number; y: number; items: MenuItem[] } | null>(null)

export function useContextMenu() {
  return {
    menu,
    /** Opens at the pointer, in place of the webview's own menu. */
    open(event: MouseEvent, items: MenuItem[]) {
      if (!items.length) return
      event.preventDefault()
      event.stopPropagation()
      menu.value = { x: event.clientX, y: event.clientY, items }
    },
    close() {
      menu.value = null
    },
  }
}
