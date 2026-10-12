import { createRouter, createWebHashHistory } from 'vue-router'

// Hash routes: the PC only serves `/`, so everything after `#` stays in the browser.
export const watchRouter = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: '/', name: 'home', component: () => import('./views/WatchHome.vue') },
    { path: '/clip/:id', name: 'clip', component: () => import('./views/WatchClip.vue'), props: true },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
})
