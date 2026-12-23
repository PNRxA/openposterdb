import { describe, it, expect, vi, beforeEach } from 'vitest'
import { reactive } from 'vue'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import SettingsView from '@/views/SettingsView.vue'
import { shadcnStubs } from '@/__tests__/stubs'

const { Select, SelectTrigger, SelectValue, SelectItem } = shadcnStubs
const SelectContent = { ...shadcnStubs.SelectContent, inheritAttrs: false }

const mockAdminApi = vi.hoisted(() => ({
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
  previewPoster: vi.fn().mockResolvedValue({ ok: true, blob: () => Promise.resolve(new Blob()) }),
  previewLogo: vi.fn().mockResolvedValue({ ok: true, blob: () => Promise.resolve(new Blob()) }),
  previewBackdrop: vi.fn().mockResolvedValue({ ok: true, blob: () => Promise.resolve(new Blob()) }),
  previewEpisode: vi.fn().mockResolvedValue({ ok: true, blob: () => Promise.resolve(new Blob()) }),
  getStats: vi.fn(),
  clearPosters: vi.fn(),
  clearLogos: vi.fn(),
  clearBackdrops: vi.fn(),
  clearEpisodes: vi.fn(),
}))

vi.mock('@/lib/api', () => ({
  adminApi: mockAdminApi,
}))

const route = reactive({ query: {} as Record<string, string> })
const replace = vi.fn((to: { query: Record<string, string> }) => {
  route.query = to.query
})
vi.mock('vue-router', () => ({
  useRoute: () => route,
  useRouter: () => ({ replace }),
}))

const defaultSettings = {
  image_source: 't',
  lang: 'en',
  textless: false,
  fanart_available: true,
  ratings_limit: 3,
  ratings_order: 'mal,imdb,lb,rt,rta,mc,tmdb,trakt',
  ratings_exclude: '',
  free_api_key_enabled: false,
  poster_position: 'bc',
  logo_ratings_limit: 3,
  backdrop_ratings_limit: 3,
  poster_badge_style: 'h',
  logo_badge_style: 'h',
  backdrop_badge_style: 'v',
  poster_label_style: 't',
  logo_label_style: 't',
  backdrop_label_style: 't',
  poster_badge_direction: 'd',
  poster_badge_split: false,
  backdrop_position: 'tr',
  backdrop_badge_direction: 'v',
  backdrop_edge_inset_x: 0,
  backdrop_edge_inset_y: 0,
  episode_ratings_limit: 1,
  episode_badge_style: 'v',
  episode_label_style: 'o',
  episode_badge_size: 'l',
  episode_position: 'tr',
  episode_badge_direction: 'v',
  episode_blur: false,
}

const response = (body: unknown) => ({ ok: true, json: () => Promise.resolve(body) })
const stats = { total_images: 4812, total_api_keys: 4, total_posters: 2904, total_logos: 641, total_backdrops: 986, total_episodes: 281 }

/** Opens on `tab`, as a link with ?tab= would. */
function mountView(tab?: string) {
  route.query = tab ? { tab } : {}
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return mount(SettingsView, {
    global: {
      plugins: [createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: {
        Select, SelectTrigger, SelectValue, SelectContent, SelectItem,
        ClearCacheButton: {
          template: '<button @click="$emit(\'cleared\', \'Cache cleared — removed 7 cached images.\')">Clear cache</button>',
          emits: ['cleared'],
        },
      },
    },
  })
}

describe('SettingsView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    mockAdminApi.getStats.mockResolvedValue(response(stats))
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(defaultSettings),
    })
  })

  it('renders settings heading', async () => {
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.text()).toContain('Settings')
    expect(wrapper.text()).toContain('Used by every API key without its own settings')
  })

  it('loads and displays current settings with fanart enabled', async () => {
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          image_source: 'f',
          lang: 'de',
          textless: true,
        }),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.find('[data-testid="fanart"]').attributes('aria-checked')).toBe('true')
    route.query = { tab: 'poster' }
    await flushPromises()
    expect(wrapper.find('[data-testid="textless"]').attributes('aria-checked')).toBe('true')
  })

  it('shows the Fanart.tv switch when fanart is available', async () => {
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.find('[data-testid="fanart"]').exists()).toBe(true)
  })

  it('hides fanart options when not available', async () => {
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          fanart_available: false,
        }),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.find('[data-testid="fanart"]').exists()).toBe(false)
  })

  it('auto-saves when the Fanart.tv switch is toggled', async () => {
    vi.useFakeTimers()
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView()
    await flushPromises()

    // Check fanart to trigger auto-save
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        image_source: 'f',
        lang: 'en',
        textless: false,
      }),
    )
    vi.useRealTimers()
  })

  it('shows saved indicator after auto-save', async () => {
    vi.useFakeTimers()
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView()
    await flushPromises()

    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(wrapper.find('[data-status="saved"]').text()).toBe('Saved')
    vi.useRealTimers()
  })

  it('shows error message on auto-save failure', async () => {
    vi.useFakeTimers()
    mockAdminApi.updateSettings.mockResolvedValue({
      ok: false,
      json: () => Promise.resolve({ error: 'Invalid language' }),
    })

    const wrapper = mountView()
    await flushPromises()

    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(wrapper.text()).toContain('Invalid language')
    vi.useRealTimers()
  })

  it('includes ratings fields in auto-save payload', async () => {
    vi.useFakeTimers()
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          ratings_limit: 3,
          ratings_order: 'mal,imdb,trakt,rt,rta,mc,tmdb,lb',
        }),
    })
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView()
    await flushPromises()

    // Toggle fanart to trigger auto-save
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        ratings_limit: 3,
        ratings_order: expect.stringContaining('mal'),
      }),
    )
    vi.useRealTimers()
  })

  it('shows generic error on network failure', async () => {
    vi.useFakeTimers()
    mockAdminApi.updateSettings.mockRejectedValue(new Error('Network error'))

    const wrapper = mountView()
    await flushPromises()

    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(wrapper.text()).toContain('Failed to save')
    vi.useRealTimers()
  })

  // --- Free API Key toggle ---

  it('renders Free API Key section', async () => {
    const wrapper = mountView('server')
    await flushPromises()

    expect(wrapper.text()).toContain('Free API key')
    expect(wrapper.text()).toContain('t0-free-rpdb')
  })

  it('shows toggle as disabled by default', async () => {
    const wrapper = mountView('server')
    await flushPromises()

    const toggle = wrapper.find('[data-testid="free-api-key"]')
    expect(toggle.exists()).toBe(true)
    expect(toggle.attributes('aria-checked')).toBe('false')
    expect(wrapper.text()).toContain('Requests with this key are refused.')
  })

  it('shows toggle as enabled when settings say so', async () => {
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          free_api_key_enabled: true,
        }),
    })

    const wrapper = mountView('server')
    await flushPromises()

    const toggle = wrapper.find('[data-testid="free-api-key"]')
    expect(toggle.attributes('aria-checked')).toBe('true')
    expect(wrapper.text()).toContain('Requests with this key are served.')
  })

  it('toggles free API key and calls updateSettings', async () => {
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView('server')
    await flushPromises()

    const toggle = wrapper.find('[data-testid="free-api-key"]')
    await toggle.trigger('click')
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        free_api_key_enabled: true,
      }),
    )
  })

  it('auto-save does not include free_api_key_enabled', async () => {
    vi.useFakeTimers()
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          free_api_key_enabled: true,
        }),
    })
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView()
    await flushPromises()

    // Toggle fanart to trigger auto-save
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.not.objectContaining({
        free_api_key_enabled: expect.anything(),
      }),
    )
    vi.useRealTimers()
  })

  it('auto-save payload includes episode settings', async () => {
    vi.useFakeTimers()
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          episode_ratings_limit: 2,
          episode_badge_style: 'h',
          episode_label_style: 'i',
          episode_badge_size: 's',
          episode_position: 'tl',
          episode_badge_direction: 'h',
          episode_blur: true,
        }),
    })
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView()
    await flushPromises()

    // Toggle fanart to trigger auto-save
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    vi.advanceTimersByTime(700)
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        episode_ratings_limit: 2,
        episode_badge_style: 'h',
        episode_label_style: 'i',
        episode_badge_size: 's',
        episode_position: 'tl',
        episode_badge_direction: 'h',
        episode_blur: true,
      }),
    )
    vi.useRealTimers()
  })

  it('toggleFreeApiKey payload includes episode fields', async () => {
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView('server')
    await flushPromises()

    const toggle = wrapper.find('[data-testid="free-api-key"]')
    await toggle.trigger('click')
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        episode_ratings_limit: 1,
        episode_badge_style: 'v',
        episode_label_style: 'o',
        episode_badge_size: 'l',
        episode_position: 'tr',
        episode_badge_direction: 'v',
        episode_blur: false,
      }),
    )
  })

  it('toggleFreeApiKey payload preserves backdrop position, direction, and edge insets', async () => {
    // Regression guard: the toggle must forward the full settings, not a curated
    // subset. A previous payload omitted these backdrop fields, so flipping the
    // free-key switch silently reset them to their serde defaults on the server.
    mockAdminApi.getSettings.mockResolvedValue({
      ok: true,
      json: () =>
        Promise.resolve({
          ...defaultSettings,
          backdrop_position: 'bl',
          backdrop_badge_direction: 'h',
          backdrop_edge_inset_x: 12,
          backdrop_edge_inset_y: 7,
        }),
    })
    mockAdminApi.updateSettings.mockResolvedValue({ ok: true })

    const wrapper = mountView('server')
    await flushPromises()

    const toggle = wrapper.find('[data-testid="free-api-key"]')
    await toggle.trigger('click')
    await flushPromises()

    expect(mockAdminApi.updateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        free_api_key_enabled: true,
        backdrop_position: 'bl',
        backdrop_badge_direction: 'h',
        backdrop_edge_inset_x: 12,
        backdrop_edge_inset_y: 7,
      }),
    )
  })

  it('has a Cache section that shows a message after clearing', async () => {
    const wrapper = mountView('server')
    await flushPromises()

    expect(wrapper.text()).toContain('Cache')
    const clearButton = wrapper.findAll('button').find((b) => b.text().includes('Clear cache'))
    expect(clearButton).toBeDefined()

    await clearButton!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Cache cleared')
  })

  it('locks the free key switch when the environment controls it', async () => {
    mockAdminApi.getSettings.mockResolvedValue(response({ ...defaultSettings, free_api_key_locked: true }))
    const wrapper = mountView('server')
    await flushPromises()

    expect(wrapper.find('[data-testid="free-api-key"]').attributes('disabled')).toBeDefined()
    expect(wrapper.text()).toContain('FREE_KEY_ENABLED')
  })

  it.each([
    ['refused', () => Promise.resolve({ ok: false, json: () => Promise.resolve({ error: 'Nope' }) }), 'Nope'],
    ['lost', () => Promise.reject(new Error('offline')), 'Failed to save'],
  ])('keeps the free key switch usable when the change is %s', async (_, answer, message) => {
    mockAdminApi.updateSettings.mockImplementation(answer)
    const wrapper = mountView('server')
    await flushPromises()
    const toggle = wrapper.find('[data-testid="free-api-key"]')
    await toggle.trigger('click')
    await flushPromises()

    expect(wrapper.find('[role="alert"]').text()).toBe(message)
    expect(toggle.attributes('aria-checked')).toBe('false')
    expect(toggle.attributes('disabled')).toBeUndefined()
  })

  it('switching the free key after an edit does not bring the old settings back', async () => {
    let stored: Record<string, unknown> = { ...defaultSettings }
    mockAdminApi.getSettings.mockImplementation(() => Promise.resolve(response({ ...stored })))
    mockAdminApi.updateSettings.mockImplementation((s: object) => {
      stored = { ...stored, ...s }
      return Promise.resolve({ ok: true })
    })
    const wrapper = mountView()
    await flushPromises()
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    await flushPromises()

    route.query = { tab: 'server' }
    await flushPromises()
    await wrapper.find('[data-testid="free-api-key"]').trigger('click')
    await flushPromises()
    expect(stored).toMatchObject({ image_source: 'f', free_api_key_enabled: true })
  })

  it('keeps a form edit made while the free key is being saved', async () => {
    let stored: Record<string, unknown> = { ...defaultSettings }
    mockAdminApi.getSettings.mockImplementation(() => Promise.resolve(response({ ...stored })))
    const finish: (() => void)[] = []
    mockAdminApi.updateSettings.mockImplementation(
      (s: object) =>
        new Promise((resolve) =>
          finish.push(() => {
            stored = { ...stored, ...s }
            resolve({ ok: true })
          }),
        ),
    )
    const wrapper = mountView('server')
    await flushPromises()
    await wrapper.find('[data-testid="free-api-key"]').trigger('click')
    await flushPromises()
    route.query = {}
    await flushPromises()
    await wrapper.find('[data-testid="fanart"]').trigger('click')
    await flushPromises()

    // The form's write waits for the one under way.
    expect(finish).toHaveLength(1)
    finish[0]!()
    await flushPromises()
    expect(finish).toHaveLength(2)
    finish[1]!()
    await flushPromises()
    expect(stored).toMatchObject({ image_source: 'f', free_api_key_enabled: true })
    expect(wrapper.find('[data-testid="fanart"]').attributes('aria-checked')).toBe('true')
  })

  it('clears one type after asking, and refreshes the counts', async () => {
    mockAdminApi.clearLogos.mockResolvedValue(response({ meta_deleted: 641 }))
    const wrapper = mountView('server')
    await flushPromises()
    expect(wrapper.text()).toContain('641 cached')
    mockAdminApi.getStats.mockClear()

    await wrapper.findAll('button').find((b) => b.text() === 'Clear logos')!.trigger('click')
    await flushPromises()
    expect(mockAdminApi.clearLogos).not.toHaveBeenCalled()
    expect(document.querySelector('[role="dialog"]')!.textContent).toContain('(641 logos)?')
    const dialog = document.querySelector('[role="dialog"]')!
    ;[...dialog.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Clear logos')!.click()
    await flushPromises()

    expect(mockAdminApi.clearLogos).toHaveBeenCalled()
    expect(mockAdminApi.clearPosters).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Cleared 641 cached logos.')
    expect(mockAdminApi.getStats).toHaveBeenCalled()
    wrapper.unmount()
  })

  // --- Page ---

  it('keeps the tab in the URL', async () => {
    const wrapper = mountView('backdrop')
    await flushPromises()
    expect(wrapper.find('[data-testid="backdrop-position"]').exists()).toBe(true)

    const logo = wrapper.findAll('[role="tab"]').find((t) => t.text() === 'Logo')
    await logo!.trigger('mousedown', { button: 0 })
    await flushPromises()
    expect(route.query.tab).toBe('logo')
    expect(wrapper.find('[data-testid="logo-badge-style"]').exists()).toBe(true)
  })

  it('falls back to General for an unknown tab', async () => {
    const wrapper = mountView('nonsense')
    await flushPromises()
    expect(wrapper.find('[role="tab"][aria-selected="true"]').text()).toBe('General')
  })

  it('shows an error with a retry, and still offers to clear the cache', async () => {
    mockAdminApi.getSettings.mockResolvedValue({ ok: false })
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toContain('Failed to load settings')
    expect(wrapper.text()).toContain('Clear cache')
    expect(wrapper.find('[data-testid="free-api-key"]').attributes('disabled')).toBeDefined()

    mockAdminApi.getSettings.mockResolvedValue(response(defaultSettings))
    await wrapper.find('[role="alert"] button').trigger('click')
    await flushPromises()
    expect(wrapper.find('[data-testid="fanart"]').exists()).toBe(true)
  })
})
