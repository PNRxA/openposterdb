import { describe, it, expect, vi, beforeEach, afterEach, type MockInstance } from 'vitest'
import { mount, flushPromises, enableAutoUnmount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import ApiKeysView from '@/views/ApiKeysView.vue'
import { ADMIN_STATS_KEY } from '@/lib/useAdminStats'

const mockKeysApi = vi.hoisted(() => ({
  list: vi.fn(),
  create: vi.fn(),
  delete: vi.fn(),
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
  deleteSettings: vi.fn(),
}))

const mockAdminApi = vi.hoisted(() => ({
  previewPoster: vi.fn().mockResolvedValue({ ok: true, blob: () => Promise.resolve(new Blob()) }),
}))

vi.mock('@/lib/api', () => ({
  keysApi: mockKeysApi,
  adminApi: mockAdminApi,
}))

const RenderSettingsForm = {
  name: 'RenderSettingsForm',
  template: '<div data-testid="settings-form" />',
  props: ['settings', 'uid', 'layout', 'loadSettings', 'saveSettings', 'resetSettings'],
  setup(_: unknown, { expose }: { expose: (exposed: object) => void }) {
    expose({ isDefault: false, saving: false, reset: vi.fn() })
  },
}

const sampleKeys = [
  {
    id: 1,
    name: 'jellyfin-prod',
    key_prefix: 'opdb_abc',
    created_at: '2026-01-01 08:00:00',
    last_used_at: null,
    has_custom_settings: false,
  },
  {
    id: 2,
    name: 'plex-dev',
    key_prefix: 'opdb_xyz',
    created_at: '2026-02-01 08:00:00',
    last_used_at: '2026-03-01 10:30:00',
    has_custom_settings: true,
  },
]

let invalidate: MockInstance<QueryClient['invalidateQueries']>

function mountView() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  invalidate = vi.spyOn(queryClient, 'invalidateQueries')
  return mount(ApiKeysView, {
    global: {
      plugins: [createPinia(), [VueQueryPlugin, { queryClient }]],
      stubs: { RenderSettingsForm },
    },
  })
}

type View = ReturnType<typeof mountView>

const findButton = (wrapper: View, name: string) =>
  wrapper.findAll('button').find((b) => (b.attributes('aria-label') ?? b.text()) === name)!

/** Dialogs render in the body, outside the wrapper. */
const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')
async function clickInDialog(name: string) {
  const button = [...dialog()!.querySelectorAll('button')].find((b) => b.textContent!.trim() === name)
  button!.click()
  await flushPromises()
}

const banner = (wrapper: View) => wrapper.find('[data-testid="new-key"]')
const listKeys = (keys: unknown[]) => mockKeysApi.list.mockResolvedValue({ ok: true, json: () => Promise.resolve(keys) })

async function createKey(wrapper: View, name: string) {
  await wrapper.find('input').setValue(name)
  await wrapper.find('form').trigger('submit')
  await flushPromises()
}

const invalidated = () => invalidate.mock.calls.map(([filter]) => filter?.queryKey)

enableAutoUnmount(afterEach)

describe('ApiKeysView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    mockKeysApi.list.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve([]),
    })
  })

  it('renders key list from mocked API response', async () => {
    mockKeysApi.list.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleKeys),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('jellyfin-prod')
    expect(wrapper.text()).toContain('plex-dev')
    expect(wrapper.text()).toContain('opdb_abc')
    expect(wrapper.text()).toContain('opdb_xyz')
  })

  it('shows "No API keys yet." when empty', async () => {
    mockKeysApi.list.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve([]),
    })

    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('No API keys yet.')
  })

  it('has a refresh button that triggers refetch', async () => {
    mockKeysApi.list.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleKeys),
    })

    const wrapper = mountView()
    await flushPromises()

    mockKeysApi.list.mockClear()
    mockKeysApi.list.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve([sampleKeys[0]]),
    })

    const refreshButton = wrapper.findAll('button').find((b) => b.text().includes('Refresh'))
    expect(refreshButton).toBeDefined()

    await refreshButton!.trigger('click')
    await flushPromises()

    expect(mockKeysApi.list).toHaveBeenCalled()
  })

  it('has a settings and a delete button for each key', async () => {
    listKeys(sampleKeys)
    const wrapper = mountView()
    await flushPromises()

    for (const { name } of sampleKeys) {
      expect(findButton(wrapper, `Settings for ${name}`)).toBeDefined()
      expect(findButton(wrapper, `Delete ${name}`)).toBeDefined()
    }
  })

  it('shows the dates, last use and whose settings each key has', async () => {
    listKeys(sampleKeys)
    const wrapper = mountView()
    await flushPromises()

    const [first, second] = wrapper.findAll('[data-testid="api-key"]').map((row) => row.text())
    expect(first).toContain('2026-01-01')
    expect(first).not.toContain('08:00')
    expect(first).toContain('Never used')
    expect(first).toContain('Global defaults')
    expect(second).toContain('Last used 2026-03-01')
    expect(second).toContain('Own settings')
    expect(wrapper.text()).toContain('2 keys')
  })

  it('shows a loading state, then an error with a retry', async () => {
    mockKeysApi.list.mockResolvedValue({ ok: false })
    const wrapper = mountView()
    expect(wrapper.text()).toContain('Loading keys...')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toContain('Failed to load API keys')
    expect(wrapper.text()).not.toContain('No API keys yet.')

    listKeys(sampleKeys)
    await wrapper.find('[role="alert"] button').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('plex-dev')
  })

  it('creates key and shows raw key value in a banner', async () => {
    mockKeysApi.create.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ key: 'opdb_xxx123' }),
    })

    const wrapper = mountView()
    await flushPromises()

    // Fill in key name and submit
    const input = wrapper.find('input')
    await input.setValue('my-new-key')
    const form = wrapper.find('form')
    await form.trigger('submit')
    await flushPromises()

    expect(mockKeysApi.create).toHaveBeenCalledWith('my-new-key')
    expect(banner(wrapper).exists()).toBe(true)
    expect(banner(wrapper).text()).toContain('opdb_xxx123')
  })

  it('shows error when create fails', async () => {
    mockKeysApi.create.mockResolvedValue({
      ok: false,
      json: () => Promise.resolve({ error: 'Name already taken' }),
    })

    const wrapper = mountView()
    await flushPromises()

    const input = wrapper.find('input')
    await input.setValue('duplicate-key')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(wrapper.find('.text-destructive').exists()).toBe(true)
    expect(wrapper.text()).toContain('Name already taken')
  })

  it('dismisses newly created key', async () => {
    mockKeysApi.create.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ key: 'opdb_dismiss' }),
    })

    const wrapper = mountView()
    await flushPromises()

    const input = wrapper.find('input')
    await input.setValue('temp-key')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(banner(wrapper).exists()).toBe(true)

    // Click Dismiss
    const dismissButton = wrapper.findAll('button').find((b) => b.text().includes('Dismiss'))
    expect(dismissButton).toBeDefined()
    await dismissButton!.trigger('click')
    await flushPromises()

    expect(banner(wrapper).exists()).toBe(false)
  })

  it('copies the new key', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
    mockKeysApi.create.mockResolvedValue({ ok: true, json: () => Promise.resolve({ key: 'opdb_copy' }) })
    const wrapper = mountView()
    await flushPromises()
    await createKey(wrapper, 'temp-key')

    await findButton(wrapper, 'Copy key').trigger('click')
    await flushPromises()
    expect(writeText).toHaveBeenCalledWith('opdb_copy')
    expect(findButton(wrapper, 'Copied')).toBeDefined()
    vi.unstubAllGlobals()
  })

  it('says so when the key cannot be copied', async () => {
    vi.stubGlobal('navigator', { ...navigator, clipboard: undefined })
    mockKeysApi.create.mockResolvedValue({ ok: true, json: () => Promise.resolve({ key: 'opdb_copy' }) })
    const wrapper = mountView()
    await flushPromises()
    await createKey(wrapper, 'temp-key')

    await findButton(wrapper, 'Copy key').trigger('click')
    await flushPromises()
    expect(banner(wrapper).find('[role="alert"]').text()).toContain('Could not copy')
    vi.unstubAllGlobals()
  })

  it('refreshes the list and the key count after creating', async () => {
    mockKeysApi.create.mockResolvedValue({ ok: true, json: () => Promise.resolve({ key: 'opdb_new' }) })
    const wrapper = mountView()
    await flushPromises()
    await createKey(wrapper, 'temp-key')
    expect(invalidated()).toEqual([['api-keys'], ADMIN_STATS_KEY])
  })

  it('deletes key after confirmation', async () => {
    listKeys(sampleKeys)
    mockKeysApi.delete.mockResolvedValue({ ok: true })
    const wrapper = mountView()
    await flushPromises()

    await findButton(wrapper, 'Delete jellyfin-prod').trigger('click')
    await flushPromises()
    expect(dialog()!.textContent).toContain('Delete jellyfin-prod?')
    expect(mockKeysApi.delete).not.toHaveBeenCalled()

    await clickInDialog('Delete key')
    expect(mockKeysApi.delete).toHaveBeenCalledWith(sampleKeys[0]!.id)
    expect(dialog()).toBeNull()
    expect(invalidated()).toEqual([['api-keys'], ADMIN_STATS_KEY])
  })

  it('cancels delete when confirmation declined', async () => {
    listKeys(sampleKeys)
    const wrapper = mountView()
    await flushPromises()

    await findButton(wrapper, 'Delete jellyfin-prod').trigger('click')
    await flushPromises()
    await clickInDialog('Cancel')

    expect(dialog()).toBeNull()
    expect(mockKeysApi.delete).not.toHaveBeenCalled()
  })

  it('stays open while deleting, so the result is not lost', async () => {
    listKeys(sampleKeys)
    let finish!: (res: unknown) => void
    mockKeysApi.delete.mockReturnValue(new Promise((resolve) => (finish = resolve)))
    const wrapper = mountView()
    await flushPromises()
    await findButton(wrapper, 'Delete jellyfin-prod').trigger('click')
    await flushPromises()
    await clickInDialog('Delete key')

    dialog()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await flushPromises()
    expect(dialog()).not.toBeNull()
    expect([...dialog()!.querySelectorAll('button')].map((b) => b.textContent!.trim())).toEqual(['Cancel', 'Delete key'])

    finish({ ok: true })
    await flushPromises()
    expect(dialog()).toBeNull()
    expect(invalidated()).toEqual([['api-keys'], ADMIN_STATS_KEY])
  })

  it('keeps the dialog open with the reason when delete fails', async () => {
    listKeys(sampleKeys)
    mockKeysApi.delete.mockRejectedValue(new Error('offline'))
    const wrapper = mountView()
    await flushPromises()

    await findButton(wrapper, 'Delete jellyfin-prod').trigger('click')
    await flushPromises()
    await clickInDialog('Delete key')
    expect(dialog()!.textContent).toContain('Failed to delete key')
  })

  describe('key settings dialog', () => {
    async function openSettings() {
      listKeys(sampleKeys)
      const wrapper = mountView()
      await flushPromises()
      await findButton(wrapper, 'Settings for plex-dev').trigger('click')
      await flushPromises()
      return wrapper
    }

    it("shows the key's settings and updates the list when they are saved or reset", async () => {
      mockKeysApi.getSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve({ lang: 'de' }) })
      mockKeysApi.updateSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve({ lang: 'fr' }) })
      mockKeysApi.deleteSettings.mockResolvedValue({ ok: true })
      const wrapper = await openSettings()

      expect(dialog()!.textContent).toContain('plex-dev')
      const form = wrapper.findComponent({ name: 'RenderSettingsForm' })
      expect(form.props()).toMatchObject({ settings: { lang: 'de' }, uid: '2', layout: 'dialog' })

      expect(await form.props('saveSettings')({ lang: 'fr' })).toEqual({ lang: 'fr' })
      expect(mockKeysApi.updateSettings).toHaveBeenCalledWith(2, { lang: 'fr' })
      expect(invalidated()).toEqual([['api-keys']])

      expect(await form.props('resetSettings')()).toBe(true)
      expect(mockKeysApi.deleteSettings).toHaveBeenCalledWith(2)
      expect(invalidated()).toEqual([['api-keys'], ['api-keys']])
    })

    it('passes on why a save failed', async () => {
      mockKeysApi.getSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve({}) })
      mockKeysApi.updateSettings.mockResolvedValue({ ok: false, json: () => Promise.resolve({ error: 'Bad' }) })
      const wrapper = await openSettings()
      const form = wrapper.findComponent({ name: 'RenderSettingsForm' })
      expect(await form.props('saveSettings')({})).toBe('Bad')
      expect(invalidated()).toEqual([])
    })

    it('shows an error with a retry when they cannot be loaded', async () => {
      mockKeysApi.getSettings.mockResolvedValue({ ok: false })
      await openSettings()
      expect(dialog()!.querySelector('[role="alert"]')!.textContent).toContain("Failed to load this key's settings")

      mockKeysApi.getSettings.mockResolvedValue({ ok: true, json: () => Promise.resolve({}) })
      await clickInDialog('Try again')
      expect(dialog()!.querySelector('[data-testid="settings-form"]')).not.toBeNull()
    })
  })
})
