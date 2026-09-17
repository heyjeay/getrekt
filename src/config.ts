/** Toggles verbose development logging across the frontend. */
export const debug = false

export function log(...args: unknown[]) {
  if (debug) console.log('[getrekt]', ...args)
}

