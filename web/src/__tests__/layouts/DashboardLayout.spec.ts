import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import DashboardLayout from '@/layouts/DashboardLayout.vue'
import { useAuthStore } from '@/stores/auth'

const getStats = vi.hoisted(() => vi.fn())
vi.mock('@/lib/api', () => ({ adminApi: { getStats } }))

const stats = {
  total_images: 4812,
  total_api_keys: 4,
  total_posters: 2904,
  total_logos: 641,
  total_backdrops: 986,
  total_episodes: 281,
}

/** Answers the sidebar's min/max-width queries as a window of this width would. */
function setWidth(width: number) {
  vi.stubGlobal('matchMedia', (query: string) => {
    const min = Number(query.match(/min-width: ([\d.]+)px/)?.[1] ?? 0)
    const max = Number(query.match(/max-width: ([\d.]+)px/)?.[1] ?? Infinity)
    return { matches: width >= min && width <= max, addEventListener() {}, removeEventListener() {} }
  })
}

async function mountLayout(path = '/admin/posters') {
  const page = { template: '<h1>Page</h1>' }
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/admin/settings', component: page, meta: { fullBleed: true } },
      { path: '/:path(.*)*', component: page },
    ],
  })
  await router.push(path)
  const wrapper = mount(DashboardLayout, {
    attachTo: document.body,
    global: {
      plugins: [router, [VueQueryPlugin, { queryClient: new QueryClient({ defaultOptions: { queries: { retry: false } } }) }]],
    },
  })
  await flushPromises()
  return { wrapper, router }
}

const counts = () => [...document.querySelectorAll('[data-testid="nav-count"]')].map((e) => e.textContent)

describe('DashboardLayout', () => {
  let auth: ReturnType<typeof useAuthStore>
  beforeEach(() => {
    setActivePinia(createPinia())
    auth = useAuthStore()
    vi.spyOn(auth, 'checkSetupRequired').mockResolvedValue(false)
    getStats.mockReset().mockResolvedValue({ ok: true, json: async () => stats })
    setWidth(1440)
  })
  afterEach(() => {
    vi.unstubAllGlobals()
    document.body.innerHTML = ''
  })

  it('groups the pages with counts and marks the current one', async () => {
    const { wrapper } = await mountLayout()
    const nav = wrapper.get('nav[aria-label="Main"]')
    expect(nav.findAll('ul').map((ul) => ul.findAll('a').map((a) => a.attributes('href')))).toEqual([
      ['/admin'],
      ['/admin/posters', '/admin/logos', '/admin/backdrops', '/admin/episodes'],
      ['/admin/keys', '/admin/settings'],
    ])
    expect(nav.findAll('[data-slot="sidebar-separator"]')).toHaveLength(2)
    expect(counts()).toEqual([2904, 641, 986, 281, 4].map((n) => n.toLocaleString()))
    expect(nav.get('[aria-current="page"]').text()).toContain('Posters')
    wrapper.unmount()
  })

  it('hides counts that are not known', async () => {
    getStats.mockResolvedValue({ ok: true, json: async () => ({ total_images: 1, total_api_keys: 0 }) })
    const first = await mountLayout()
    expect(counts()).toEqual(['0'])
    first.wrapper.unmount()

    getStats.mockResolvedValue({ ok: false })
    const second = await mountLayout()
    expect(counts()).toEqual([])
    second.wrapper.unmount()
  })

  it('has one main landmark, padded unless the route is full bleed', async () => {
    const { wrapper, router } = await mountLayout()
    expect(wrapper.findAll('main')).toHaveLength(1)
    expect(wrapper.get('main').classes()).toContain('page-x')
    await router.push('/admin/settings')
    await flushPromises()
    expect(wrapper.get('main').classes()).not.toContain('page-x')
    wrapper.unmount()
  })

  it('links the docs only when public pages are disabled', async () => {
    const { wrapper } = await mountLayout()
    expect(wrapper.find('a[href="/docs"]').exists()).toBe(false)
    auth.disablePublicPages = true
    await flushPromises()
    expect(wrapper.get('a[href="/docs"]').text()).toBe('API docs')
    wrapper.unmount()
  })

  it('signs out', async () => {
    const logout = vi.spyOn(auth, 'logout')
    const { wrapper, router } = await mountLayout()
    await wrapper.findAll('button').find((b) => b.text() === 'Sign out')!.trigger('click')
    await flushPromises()
    expect(logout).toHaveBeenCalled()
    expect(router.currentRoute.value.path).toBe('/login')
    wrapper.unmount()
  })

  it('is an icon rail with named links on tablets', async () => {
    setWidth(820)
    const { wrapper } = await mountLayout()
    expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('collapsed')
    expect(counts()).toEqual([])
    expect(wrapper.get('a[href="/admin/logos"]').text()).toBe('Logos')
    expect(wrapper.get('a[href="/admin"] img').attributes('alt')).toBe('OpenPosterDB')
    wrapper.unmount()
  })

  it('collapses and expands from a button on desktop only', async () => {
    const { wrapper } = await mountLayout()
    const toggle = wrapper.get('[data-testid="sidebar-toggle"]')
    expect(toggle.text()).toBe('Collapse sidebar')
    await toggle.trigger('click')
    expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('collapsed')
    expect(toggle.text()).toBe('Expand sidebar')
    await toggle.trigger('click')
    expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('expanded')
    wrapper.unmount()

    setWidth(820)
    const tablet = await mountLayout()
    expect(tablet.wrapper.find('[data-testid="sidebar-toggle"]').exists()).toBe(false)
    tablet.wrapper.unmount()
  })

  it('is a sheet behind a menu button on phones', async () => {
    setWidth(390)
    const { wrapper } = await mountLayout()
    expect(document.querySelector('nav[aria-label="Main"]')).toBeNull()
    await wrapper.get('button[aria-label="Open menu"]').trigger('click')
    await flushPromises()
    expect(document.querySelector('[role="dialog"] nav[aria-label="Main"]')).not.toBeNull()
    expect(counts()).toHaveLength(5)
    wrapper.unmount()
  })
})
