import { createRouter, createWebHashHistory } from 'vue-router'

export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/island', name: 'island', component: () => import('@/views/IslandView.vue') },
    {
      path: '/',
      component: () => import('@/layout/MainLayout.vue'),
      children: [
        { path: '', name: 'library', component: () => import('@/views/LibraryView.vue') },
        { path: 'clip/:id', name: 'clip', component: () => import('@/views/ClipView.vue'), props: true },
        { path: 'feed', name: 'feed', component: () => import('@/views/FeedView.vue') },
        { path: 'settings', name: 'settings', component: () => import('@/views/SettingsView.vue') },
      ],
    },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
})

export function routeForWindow(label: string) {
  if (label === 'island') return '/island'
  return '/'
}
