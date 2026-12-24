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

const mediaQueries = new Set<{ update: () => void }>()
let windowWidth = 1440

/** Answers the sidebar's min/max-width queries as a window of this width would, now and after a resize. */
function setWidth(width: number) {
  windowWidth = width
  vi.stubGlobal('matchMedia', (query: string) => {
    const min = Number(query.match(/min-width: ([\d.]+)px/)?.[1] ?? 0)
    const max = Number(query.match(/max-width: ([\d.]+)px/)?.[1] ?? Infinity)
    const list = Object.assign(new EventTarget(), { matches: false, update() {} })
    const read = () => windowWidth >= min && windowWidth <= max
    list.matches = read()
    list.update = () => {
      if (list.matches === read()) return
      list.matches = read()
      list.dispatchEvent(Object.assign(new Event('change'), { matches: list.matches }))
    }
    mediaQueries.add(list)
    return list
  })
}

async function resize(width: number) {
  windowWidth = width
  mediaQueries.forEach((list) => list.update())
  await flushPromises()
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

const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')
const counts = () => [...document.querySelectorAll('[data-testid="nav-count"]')].map((e) => e.textContent)

describe('DashboardLayout', () => {
  let auth: ReturnType<typeof useAuthStore>
  beforeEach(() => {
    setActivePinia(createPinia())
    auth = useAuthStore()
    vi.spyOn(auth, 'checkSetupRequired').mockResolvedValue(false)
    getStats.mockReset().mockResolvedValue({ ok: true, json: async () => stats })
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
    setWidth(1440)
  })
  afterEach(() => {
    vi.unstubAllGlobals()
    mediaQueries.clear()
    document.body.innerHTML = ''
  })

  it('groups the pages with counts and marks the current one', async () => {
    const { wrapper } = await mountLayout()
    const nav = wrapper.get('nav[aria-label="Main"]')
    expect(nav.findAll('ul').map((ul) => ul.findAll('a').map((a) => a.attributes('href')))).toEqual([
      ['/admin', '/admin/stats'],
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

  it('collapses and expands in place on desktop', async () => {
    const { wrapper } = await mountLayout()
    const toggle = wrapper.get('[data-testid="sidebar-toggle"]')
    expect(toggle.text()).toBe('Collapse sidebar')
    await toggle.trigger('click')
    expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('collapsed')
    expect(toggle.text()).toBe('Expand sidebar')
    await toggle.trigger('click')
    expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('expanded')
    expect(toggle.attributes('aria-haspopup')).toBeUndefined()
    expect(dialog()).toBeNull()
    wrapper.unmount()
  })

  describe('expanded from the rail on tablets', () => {
    async function openSheet() {
      setWidth(820)
      const mounted = await mountLayout()
      const toggle = mounted.wrapper.get<HTMLElement>('[data-testid="sidebar-toggle"]')
      await toggle.trigger('click')
      await flushPromises()
      return { ...mounted, toggle }
    }
    // The focus scope hands focus back in a timeout.
    const settle = () => new Promise((resolve) => setTimeout(resolve, 10))

    it('opens the full sidebar over the rail', async () => {
      auth.disablePublicPages = true
      document.cookie = 'sidebar_state=; max-age=0'
      const { wrapper, toggle } = await openSheet()
      expect(toggle.text()).toBe('Expand sidebar')
      expect(toggle.attributes('aria-haspopup')).toBe('dialog')
      expect(toggle.attributes('aria-expanded')).toBe('true')
      expect(wrapper.get('[data-slot="sidebar"]').attributes('data-state')).toBe('collapsed')

      const sheet = dialog()!
      expect(document.getElementById(sheet.getAttribute('aria-labelledby')!)?.textContent).toBe('Menu')
      expect(sheet.className).toContain('left-0')
      expect(sheet.querySelectorAll('nav a')).toHaveLength(8)
      expect(sheet.querySelectorAll('[data-testid="nav-count"]')).toHaveLength(5)
      expect(sheet.querySelector('a[href="/admin"]')?.textContent).toMatch(/OpenPosterDB\s*v\d/)
      expect(sheet.querySelector('a[href="/docs"]')).not.toBeNull()
      expect(sheet.textContent).toContain('Sign out')
      expect(sheet.querySelector('[data-testid="sidebar-toggle"]')).toBeNull()
      expect(document.cookie).not.toContain('sidebar_state')
      wrapper.unmount()
    })

    it.each(['/admin/logos', '/admin/posters'])('closes on choosing %s from Posters', async (path) => {
      const { wrapper, router } = await openSheet()
      dialog()!.querySelector<HTMLElement>(`a[href="${path}"]`)!.click()
      await flushPromises()
      expect(dialog()).toBeNull()
      expect(router.currentRoute.value.path).toBe(path)
      wrapper.unmount()
    })

    it('returns focus to the button on Escape and on Close', async () => {
      const { wrapper, toggle } = await openSheet()
      dialog()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
      await settle()
      expect(dialog()).toBeNull()
      expect(document.activeElement).toBe(toggle.element)
      expect(toggle.attributes('aria-expanded')).toBe('false')

      await toggle.trigger('click')
      await flushPromises()
      ;[...dialog()!.querySelectorAll('button')].find((b) => b.textContent === 'Close')!.click()
      await settle()
      expect(dialog()).toBeNull()
      expect(document.activeElement).toBe(toggle.element)
      wrapper.unmount()
    })

    it('toggles with the keyboard shortcut', async () => {
      setWidth(820)
      const { wrapper } = await mountLayout()
      const press = async () => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'b', ctrlKey: true }))
        await settle()
      }
      await press()
      expect(dialog()).not.toBeNull()
      await press()
      expect(dialog()).toBeNull()
      expect(document.activeElement).toBe(wrapper.get('[data-testid="sidebar-toggle"]').element)
      wrapper.unmount()
    })

    it.each([390, 1440])('closes for good when resized to %ipx', async (width) => {
      const { wrapper } = await openSheet()
      await resize(width)
      await settle()
      expect(dialog()).toBeNull()
      expect(document.body.style.pointerEvents).not.toBe('none')
      expect(document.body.style.overflow).not.toBe('hidden')
      expect(document.querySelectorAll('nav[aria-label="Main"]')).toHaveLength(width < 768 ? 0 : 1)
      await resize(820)
      expect(dialog()).toBeNull()
      wrapper.unmount()
    })
  })

  it('is a sheet behind a menu button on phones', async () => {
    setWidth(390)
    const { wrapper } = await mountLayout()
    expect(document.querySelector('nav[aria-label="Main"]')).toBeNull()
    await wrapper.get('button[aria-label="Open menu"]').trigger('click')
    await flushPromises()
    expect(document.querySelector('[role="dialog"] nav[aria-label="Main"]')).not.toBeNull()
    expect(dialog()!.className).toContain('right-0')
    expect(counts()).toHaveLength(5)
    wrapper.unmount()
  })
})
