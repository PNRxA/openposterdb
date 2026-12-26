import { describe, it, expect, vi, beforeEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createRouter, createWebHistory, type RouteLocationNormalized, type RouteLocationNormalizedLoaded } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import appRouter, { routeGuard, scrollBehavior } from '@/router/index'

vi.stubGlobal('sessionStorage', {
  getItem: vi.fn(() => null),
  setItem: vi.fn(),
  removeItem: vi.fn(),
})

function makeRouter() {
  const router = createRouter({
    history: createWebHistory(),
    routes: [
      {
        path: '/',
        name: 'landing',
        component: { template: '<div>Landing</div>' },
      },
      {
        path: '/admin',
        component: { template: '<router-view />' },
        meta: { requiresAuth: true },
        children: [
          { path: '', name: 'dashboard', component: { template: '<div>Dashboard</div>' } },
          { path: 'stats', name: 'stats', component: { template: '<div>Stats</div>' } },
          { path: 'posters', name: 'posters', component: { template: '<div>Posters</div>' } },
          { path: 'logos', name: 'logos', component: { template: '<div>Logos</div>' } },
          { path: 'backdrops', name: 'backdrops', component: { template: '<div>Backdrops</div>' } },
          { path: 'episodes', name: 'episodes', component: { template: '<div>Episodes</div>' } },
          { path: 'keys', name: 'keys', component: { template: '<div>Keys</div>' } },
        ],
      },
      {
        path: '/key-settings',
        name: 'key-settings',
        component: { template: '<div>Key Settings</div>' },
        meta: { requiresApiKey: true },
      },
      { path: '/login', name: 'login', component: { template: '<div>Login</div>' } },
      { path: '/setup', name: 'setup', component: { template: '<div>Setup</div>' } },
      { path: '/docs', name: 'docs', component: { template: '<div>Docs</div>' } },
      { path: '/legal', name: 'legal', component: { template: '<div>Legal</div>' } },
      { path: '/privacy', name: 'privacy', component: { template: '<div>Privacy</div>' } },
    ],
  })
  router.beforeEach(routeGuard)
  return router
}

describe('router', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('unauthenticated user visiting / sees landing page', async () => {
    const router = makeRouter()

    await router.push('/')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('landing')
  })

  it('unauthenticated user visiting /admin gets redirected to /login', async () => {
    const router = makeRouter()

    await router.push('/admin')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('admin user visiting / gets redirected to dashboard', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'

    await router.push('/')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('dashboard')
  })

  it('admin user visiting /login gets redirected to dashboard', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'

    await router.push('/login')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('dashboard')
  })

  it('API key user visiting / gets redirected to key-settings', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.apiKeyToken = 'jwt-token'

    await router.push('/')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('key-settings')
  })

  it('API key user visiting /login gets redirected to key-settings', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.apiKeyToken = 'jwt-token'

    await router.push('/login')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('key-settings')
  })

  it('unauthenticated user visiting /key-settings gets redirected to /login', async () => {
    const router = makeRouter()

    await router.push('/key-settings')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('API key user can access /key-settings', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.apiKeyToken = 'jwt-token'

    await router.push('/key-settings')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('key-settings')
  })

  it('admin user can access admin routes', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'

    await router.push('/admin')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('dashboard')
  })

  it('admin user can access /admin/episodes', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'

    await router.push('/admin/episodes')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('episodes')
  })

  it('unauthenticated user visiting /docs with disablePublicPages is redirected to login', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.disablePublicPages = true

    await router.push('/docs')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('unauthenticated user visiting /legal with disablePublicPages is redirected to login', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.disablePublicPages = true

    await router.push('/legal')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('unauthenticated user visiting /privacy with disablePublicPages is redirected to login', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.disablePublicPages = true

    await router.push('/privacy')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('unauthenticated user visiting / with disablePublicPages is redirected to login', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.disablePublicPages = true

    await router.push('/')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('login')
  })

  it('authenticated admin visiting /docs with disablePublicPages can access it', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'
    auth.disablePublicPages = true

    await router.push('/docs')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('docs')
  })

  it('authenticated admin visiting /privacy with disablePublicPages can access it', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.token = 'valid-token'
    auth.disablePublicPages = true

    await router.push('/privacy')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('privacy')
  })

  it('unauthenticated user visiting /docs without disablePublicPages can access it', async () => {
    const router = makeRouter()

    await router.push('/docs')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('docs')
  })

  it('unauthenticated user visiting /privacy without disablePublicPages can access it', async () => {
    const router = makeRouter()

    await router.push('/privacy')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('privacy')
  })

  it('visiting /privacy before setup redirects to setup', async () => {
    const router = makeRouter()
    const auth = useAuthStore()
    auth.setupRequired = true

    await router.push('/privacy')
    await router.isReady()

    expect(router.currentRoute.value.name).toBe('setup')
  })

  it('/privacy is a page of the app', () => {
    expect(appRouter.resolve('/privacy').name).toBe('privacy')
  })
})

describe('stats route', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('is an admin page of the app', () => {
    const route = appRouter.resolve('/admin/stats')
    expect(route.name).toBe('stats')
    expect(route.meta.title).toBe('Stats')
    expect(appRouter.resolve('/admin/stats/settings').name).toBe('settings-stats')
    expect(route.matched.some((r) => r.meta.requiresAuth)).toBe(true)
  })

  it('needs an admin session', async () => {
    const router = makeRouter()
    await router.push('/admin/stats')
    expect(router.currentRoute.value.name).toBe('login')

    const auth = useAuthStore()
    auth.apiKeyToken = 'key-token'
    await router.push('/admin/stats')
    expect(router.currentRoute.value.name).toBe('key-settings')

    auth.apiKeyToken = null
    auth.token = 'valid-token'
    await router.push('/admin/stats?range=30d')
    expect(router.currentRoute.value.name).toBe('stats')
  })
})

describe('scrollBehavior', () => {
  const router = makeRouter()
  const scroll = (to: string, from: string, saved: { left: number; top: number } | null = null) =>
    scrollBehavior(router.resolve(to) as RouteLocationNormalized, router.resolve(from) as RouteLocationNormalizedLoaded, saved)

  it('restores the position on back and forward', () => {
    const saved = { left: 0, top: 640 }
    expect(scroll('/admin/posters', '/docs', saved)).toBe(saved)
    expect(scroll('/#host', '/docs', saved)).toBe(saved)
  })

  it('opens a link to a section there', () => {
    expect(scroll('/#host', '/')).toEqual({ el: '#host' })
  })

  it('starts another page at the top, but keeps the place when only the query changes', () => {
    expect(scroll('/admin/logos', '/admin/posters')).toEqual({ top: 0 })
    expect(scroll('/admin/posters?q=tt1&page=2', '/admin/posters')).toBe(false)
  })
})
