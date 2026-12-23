import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import KeySettingsView from '@/views/KeySettingsView.vue'

const mockRouter = {
  push: vi.fn(),
  replace: vi.fn(),
}

const mockAuthStore = {
  apiKey: 'test-key',
  apiKeyInfo: null as { name: string; key_prefix: string } | null,
  logoutApiKey: vi.fn(),
}

vi.mock('vue-router', () => ({
  useRouter: () => mockRouter,
  useRoute: () => ({ query: {} }),
}))

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => mockAuthStore,
}))

const mockSelfApi = vi.hoisted(() => ({
  getInfo: vi.fn(),
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
  resetSettings: vi.fn(),
}))

vi.mock('@/lib/api', () => ({
  selfApi: mockSelfApi,
}))

const mockForm = vi.hoisted(() => ({ isDefault: false, saving: false, reset: vi.fn() }))

function mountView() {
  return mount(KeySettingsView, {
    global: {
      plugins: [createPinia()],
      stubs: {
        PublicHeader: { template: '<header><slot name="nav" /></header>' },
        'router-link': { template: '<a><slot /></a>', props: ['to'] },
        RenderSettingsForm: {
          name: 'RenderSettingsForm',
          template: '<div data-testid="settings-form">RenderSettingsForm</div>',
          props: ['settings', 'uid', 'loadSettings', 'saveSettings', 'resetSettings'],
          setup(_: unknown, { expose }: { expose: (exposed: object) => void }) {
            expose(mockForm)
          },
        },
      },
    },
  })
}

const sampleSettings = {
  image_source: 't',
  lang: 'en',
  textless: false,
  fanart_available: true,
  ratings_limit: 3,
  ratings_order: 'mal,imdb,lb,rt,rta,mc,tmdb,trakt',
  ratings_exclude: '',
  is_default: true,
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
}

describe('KeySettingsView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    mockAuthStore.apiKey = 'test-key'
    mockAuthStore.apiKeyInfo = null
    mockForm.isDefault = false
  })

  it('loads and displays key info and settings form', async () => {
    mockSelfApi.getInfo.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ name: 'my-key', key_prefix: 'abcd1234' }),
    })
    mockSelfApi.getSettings.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleSettings),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('my-key')
    expect(wrapper.text()).toContain('abcd1234')
    expect(wrapper.find('[data-testid="settings-form"]').exists()).toBe(true)
  })

  it('redirects to login when API returns error', async () => {
    mockSelfApi.getInfo.mockResolvedValue({ ok: false })
    mockSelfApi.getSettings.mockResolvedValue({ ok: false })

    mountView()
    await flushPromises()

    expect(mockAuthStore.logoutApiKey).toHaveBeenCalled()
    expect(mockRouter.replace).toHaveBeenCalledWith('/login')
  })

  it('sign out button clears session and navigates to login', async () => {
    mockSelfApi.getInfo.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ name: 'k', key_prefix: 'ab' }),
    })
    mockSelfApi.getSettings.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleSettings),
    })

    const wrapper = mountView()
    await flushPromises()

    const logoutBtn = wrapper.findAll('button').find((b) => b.text() === 'Sign out')
    expect(logoutBtn).toBeDefined()
    await logoutBtn!.trigger('click')

    expect(mockAuthStore.logoutApiKey).toHaveBeenCalled()
    expect(mockRouter.push).toHaveBeenCalledWith('/login')
  })

  it('shows heading "Image settings"', async () => {
    mockSelfApi.getInfo.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ name: 'k', key_prefix: 'ab' }),
    })
    mockSelfApi.getSettings.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleSettings),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.find('h1').text()).toContain('Image settings')
  })

  function mockLoaded() {
    mockSelfApi.getInfo.mockResolvedValue({ ok: true, json: () => Promise.resolve({ name: 'k', key_prefix: 'ab' }) })
    mockSelfApi.getSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleSettings) })
  }

  it('offers a reset when the key has settings of its own', async () => {
    mockLoaded()
    const wrapper = mountView()
    await flushPromises()

    const reset = wrapper.findAll('button').find((b) => b.text() === 'Reset to defaults')
    await reset!.trigger('click')
    expect(mockForm.reset).toHaveBeenCalled()
    expect(wrapper.text()).not.toContain('Using defaults')
  })

  it('says "Using defaults" instead when it has none', async () => {
    mockForm.isDefault = true
    mockLoaded()
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('Using defaults')
    expect(wrapper.text()).not.toContain('Reset to defaults')
  })

  it('shows an error with a retry when the server cannot be reached', async () => {
    mockSelfApi.getInfo.mockRejectedValue(new Error('offline'))
    mockSelfApi.getSettings.mockRejectedValue(new Error('offline'))
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toContain('Failed to load settings')
    expect(mockAuthStore.logoutApiKey).not.toHaveBeenCalled()

    mockLoaded()
    await wrapper.find('[role="alert"] button').trigger('click')
    await flushPromises()
    expect(wrapper.find('[data-testid="settings-form"]').exists()).toBe(true)
  })

  it('answers a save with the settings as saved, or with the reason it failed', async () => {
    mockLoaded()
    const wrapper = mountView()
    await flushPromises()
    const save = wrapper.findComponent({ name: 'RenderSettingsForm' }).props('saveSettings')

    mockSelfApi.updateSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve({ lang: 'de' }) })
    expect(await save({ lang: 'de' })).toEqual({ lang: 'de' })
    expect(mockSelfApi.updateSettings).toHaveBeenCalledWith({ lang: 'de' })

    mockSelfApi.updateSettings.mockResolvedValue({ ok: false, json: () => Promise.resolve({ error: 'Bad' }) })
    expect(await save({ lang: 'x' })).toBe('Bad')
    mockSelfApi.updateSettings.mockResolvedValue({ ok: false, json: () => Promise.reject(new Error('no body')) })
    expect(await save({ lang: 'x' })).toBe('Failed to save')
  })
})
