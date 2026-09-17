import { ref } from 'vue'
import type { IconName } from '@/components/icons/AppIcon.vue'

export interface NotchAlert {
  title: string
  detail?: string
  tone?: 'good' | 'bad'
  icon?: IconName
  action?: () => void
}

// The header's tab capsule doubles as the notification surface; one alert at a time.
const alert = ref<(NotchAlert & { id: number }) | null>(null)
let seq = 0
let timer: number | undefined

function dismiss() {
  clearTimeout(timer)
  timer = undefined
  alert.value = null
}

function notify(next: NotchAlert, ms = 4500) {
  clearTimeout(timer)
  alert.value = { ...next, id: ++seq }
  timer = window.setTimeout(dismiss, ms)
}

export function useNotch() {
  return { alert, notify, dismiss }
}
