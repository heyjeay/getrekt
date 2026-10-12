import { createRouter, createWebHashHistory } from 'vue-router'
import { recall, remember } from '@/composables/useRemembered'

export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/island', name: 'island', component: () => import('@/views/IslandView.vue') },
    { path: '/shot', name: 'shot', component: () => import('@/views/ShotSelectView.vue') },
    {
      path: '/',
      component: () => import('@/layout/MainLayout.vue'),
      children: [
        { path: '', name: 'library', component: () => import('@/views/LibraryView.vue') },
        { path: 'clip/:id', name: 'clip', component: () => import('@/views/ClipView.vue'), props: true },
        { path: 'clip/:id/edit', name: 'edit', component: () => import('@/views/EditorView.vue'), props: true },
        { path: 'feed', name: 'feed', component: () => import('@/views/FeedView.vue') },
        { path: 'settings', name: 'settings', component: () => import('@/views/SettingsView.vue') },
      ],
    },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
})

/** The three tabs along the top. A clip or the editor isn't somewhere to reopen on. */
const PAGES = ['library', 'feed', 'settings']

/**
 * Opens on the page it was last closed on, decided before anything renders. Doing this from a
 * component's mount instead would be a navigation in the middle of the first render, which leaves
 * the old page on screen while the router has already moved on.
 */
let first = true
router.beforeEach((to) => {
  if (!first) return true
  first = false
  // A window that came up on a clip, the island or the area picker is already where it belongs.
  if (to.name !== 'library') return true
  const last = recall('app.page', 'library')
  return last !== 'library' && PAGES.includes(last) ? { name: last } : true
})

// Written down as it changes, so a crash or a restart as administrator doesn't lose the place.
router.afterEach((to) => {
  if (typeof to.name === 'string' && PAGES.includes(to.name)) remember('app.page', to.name)
})

export function routeForWindow(label: string) {
  if (label === 'island') return '/island'
  if (label === 'shot-select') return '/shot'
  return '/'
}
