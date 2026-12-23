import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import DashboardView from '@/views/DashboardView.vue'

const mockAdminApi = vi.hoisted(() => ({
  getStats: vi.fn(),
  getPosters: vi.fn(),
  getLogos: vi.fn(),
  getBackdrops: vi.fn(),
  getEpisodes: vi.fn(),
  getPosterThumb: vi.fn(),
  getLogoThumb: vi.fn(),
  getBackdropThumb: vi.fn(),
  getEpisodeThumb: vi.fn(),
  getPosterImage: vi.fn(),
  getLogoImage: vi.fn(),
  getBackdropImage: vi.fn(),
  getEpisodeImage: vi.fn(),
  renderPoster: vi.fn(),
  renderLogo: vi.fn(),
  renderBackdrop: vi.fn(),
  renderEpisode: vi.fn(),
}))

vi.mock('@/lib/api', () => ({
  adminApi: mockAdminApi,
}))

const sampleStats = {
  total_images: 42,
  total_api_keys: 3,
  mem_cache_entries: 100,
  id_cache_entries: 50,
  ratings_cache_entries: 25,
  image_mem_cache_mb: 128,
  total_posters: 2904,
  total_logos: 641,
  total_backdrops: 986,
  total_episodes: 281,
}

const list = (keys: string[]) => ({
  ok: true,
  json: () =>
    Promise.resolve({
      items: keys.map((cache_key) => ({ cache_key, release_date: null, created_at: 1, updated_at: 1 })),
      total: keys.length,
      page: 1,
      page_size: 7,
    }),
})

function mountView() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return mount(DashboardView, {
    global: {
      plugins: [createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: {
        Button: {
          template: '<button @click="$emit(\'click\')" :disabled="disabled"><slot /></button>',
          props: ['disabled', 'variant', 'size'],
          emits: ['click'],
        },
        RouterLink: {
          template: '<a :data-to="JSON.stringify(to)"><slot /></a>',
          props: ['to'],
        },
        DropdownMenu: { template: '<div />' },
        Skeleton: { template: '<div data-testid="skeleton" />' },
        RefreshCw: { template: '<span />' },
        ClearCacheButton: {
          template: '<button @click="$emit(\'cleared\', \'Cache cleared — removed 42 cached images.\')">Clear cache</button>',
          emits: ['cleared'],
        },
      },
    },
  })
}

describe('DashboardView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    for (const kind of ['Posters', 'Logos', 'Backdrops', 'Episodes'] as const) {
      mockAdminApi[`get${kind}`].mockResolvedValue(list([]))
    }
    for (const kind of ['Poster', 'Logo', 'Backdrop', 'Episode'] as const) {
      mockAdminApi[`get${kind}Thumb`].mockResolvedValue({ ok: false, status: 404 })
    }
  })

  it('shows skeletons while loading', () => {
    mockAdminApi.getStats.mockReturnValue(new Promise(() => {})) // never resolves
    const wrapper = mountView()
    expect(wrapper.findAll('[data-testid="skeleton"]').length).toBeGreaterThan(0)
  })

  it('renders stats from API response', async () => {
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleStats),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('42')
    expect(wrapper.text()).toContain('3')
    expect(wrapper.text()).toContain('100')
    expect(wrapper.text()).toContain('128 MB')
  })

  it('has a refresh button', async () => {
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleStats),
    })

    const wrapper = mountView()
    await flushPromises()

    const refreshButton = wrapper.findAll('button').find((b) => b.text().includes('Refresh'))
    expect(refreshButton).toBeDefined()
  })

  it('refresh button triggers refetch', async () => {
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleStats),
    })

    const wrapper = mountView()
    await flushPromises()

    mockAdminApi.getStats.mockClear()
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ ...sampleStats, total_images: 99 }),
    })

    const refreshButton = wrapper.findAll('button').find((b) => b.text().includes('Refresh'))
    await refreshButton!.trigger('click')
    await flushPromises()

    expect(mockAdminApi.getStats).toHaveBeenCalled()
    expect(wrapper.text()).toContain('99')
  })

  it('shows a message and refetches stats when the cache is cleared', async () => {
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleStats),
    })

    const wrapper = mountView()
    await flushPromises()

    mockAdminApi.getStats.mockClear()

    // ClearCacheButton owns the confirm flow; here it emits `cleared` on click.
    const clearButton = wrapper.findAll('button').find((b) => b.text().includes('Clear cache'))
    expect(clearButton).toBeDefined()
    await clearButton!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Cache cleared')
    expect(mockAdminApi.getStats).toHaveBeenCalled() // refetched after clear
  })

  it('shows a total per type, and a dash for figures it does not have', async () => {
    mockAdminApi.getStats.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ ...sampleStats, total_logos: undefined, id_cache_entries: undefined }),
    })
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.get('[data-testid="total-poster"]').text()).toBe('2,904')
    expect(wrapper.get('[data-testid="total-episode"]').text()).toBe('281')
    expect(wrapper.find('[data-testid="total-logo"]').exists()).toBe(false)
    expect(wrapper.get('[data-testid="stat-id_cache_entries"]').text()).toBe('—')
  })

  it('lists the latest images, linked to their title', async () => {
    mockAdminApi.getStats.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleStats) })
    mockAdminApi.getPosters.mockResolvedValue(list(['imdb/tt0017925@i.zm']))
    mockAdminApi.getBackdrops.mockResolvedValue({ ok: false, status: 500 })
    const wrapper = mountView()
    await flushPromises()

    expect(mockAdminApi.getPosters).toHaveBeenCalledWith({ page: 1, page_size: 7, sort: 'updated', order: 'desc' })
    const link = wrapper.findAll('a').find((a) => a.text().includes('tt0017925'))!
    expect(JSON.parse(link.attributes('data-to')!)).toEqual({ path: '/admin/posters', query: { q: 'tt0017925' } })
    expect(wrapper.text()).toContain('No logos cached yet.')
    expect(wrapper.text()).toContain('Could not load backdrops.')
  })

  it('has the images made again that are not in memory', async () => {
    mockAdminApi.getStats.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleStats) })
    const kinds = ['Poster', 'Logo', 'Backdrop', 'Episode'] as const
    for (const kind of kinds) {
      const body = await list([`imdb/${kind}@i.zm`]).json()
      mockAdminApi[`get${kind}s`].mockResolvedValue({
        ok: true,
        json: async () => ({ ...body, items: body.items.map((item) => ({ ...item, in_memory: false })) }),
      })
      mockAdminApi[`get${kind}Image`].mockImplementation(async () =>
        Response.json({ external_cache_only: true, cdn_url: null, created_at: null }, { status: 404 }),
      )
      mockAdminApi[`render${kind}`].mockResolvedValue({ ok: false, status: 500 })
    }
    mountView()
    await flushPromises()
    for (const kind of kinds) {
      expect(mockAdminApi[`get${kind}Thumb`]).not.toHaveBeenCalled()
      expect(mockAdminApi[`render${kind}`].mock.calls).toEqual([[`imdb/${kind}%40i.zm`]])
    }
  })

  it('tries failed thumbnails again on Refresh', async () => {
    mockAdminApi.getStats.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleStats) })
    mockAdminApi.getPosters.mockResolvedValue(list(['imdb/tt1@i.zm']))
    mockAdminApi.getLogos.mockResolvedValue(list(['imdb/tt1@i.zm']))
    const wrapper = mountView()
    await flushPromises()
    const now = vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 1000)
    await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
    await flushPromises()
    now.mockRestore()
    expect(mockAdminApi.getPosterThumb).toHaveBeenCalledTimes(2)
    expect(mockAdminApi.getLogoThumb).toHaveBeenCalledTimes(2)
  })

  it('refreshes the lists along with the figures', async () => {
    mockAdminApi.getStats.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleStats) })
    const wrapper = mountView()
    await flushPromises()
    mockAdminApi.getEpisodes.mockClear()
    await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
    await flushPromises()
    expect(mockAdminApi.getEpisodes).toHaveBeenCalledTimes(1)
  })

  it('says so when the figures fail to load', async () => {
    mockAdminApi.getStats.mockResolvedValue({ ok: false, status: 500 })
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.text()).toContain('Could not load the figures.')
  })
})
