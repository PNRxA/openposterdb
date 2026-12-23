import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createRouter, createMemoryHistory } from 'vue-router'
import ImageListView from '@/components/ImageListView.vue'
import { shadcnStubs } from '../stubs'

const mockGetStats = vi.hoisted(() => vi.fn())
vi.mock('@/lib/api', () => ({ adminApi: { getStats: mockGetStats } }))

const ok = (body: unknown) => ({ ok: true, json: () => Promise.resolve(body) })
const failure = (status: number, error: string) => ({
  ok: false,
  status,
  json: () => Promise.resolve({ error }),
})
const item = (cache_key: string, extra = {}) => ({
  cache_key,
  release_date: null,
  created_at: 1710000000,
  updated_at: 1710100000,
  ...extra,
})
const list = (keys: string[], total = keys.length, page = 1) => ({
  items: keys.map((key) => item(key)),
  total,
  page,
  page_size: 50,
})

const sampleResponse = {
  items: [
    {
      cache_key: 'imdb/tt0111161',
      release_date: '1994-09-23',
      created_at: 1710000000,
      updated_at: 1710100000,
    },
    {
      cache_key: 'tmdb/550',
      release_date: '1999-10-15',
      created_at: 1710000000,
      updated_at: 1710100000,
    },
  ],
  total: 2,
  page: 1,
  page_size: 50,
}

function makeMocks() {
  return {
    listFn: vi.fn(),
    imageFn: vi.fn(),
    thumbFn: vi.fn().mockResolvedValue({ ok: false, status: 404 }),
    renderFn: vi.fn(),
    fetchFn: vi.fn(),
    deleteFn: vi.fn(),
    clearAllFn: vi.fn(),
  }
}

function makeRouter() {
  const component = { template: '<div />' }
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component },
      { path: '/other', component },
      { path: '/admin/posters', component },
    ],
  })
}

type Kind = 'poster' | 'logo' | 'backdrop' | 'episode'

function mountView(mocks: ReturnType<typeof makeMocks>, kind: Kind = 'poster', router = makeRouter()) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  return mount(ImageListView, {
    props: {
      kind,
      listFn: mocks.listFn,
      imageFn: mocks.imageFn,
      thumbFn: mocks.thumbFn,
      renderFn: mocks.renderFn,
      fetchFn: mocks.fetchFn,
      deleteFn: mocks.deleteFn,
      clearAllFn: mocks.clearAllFn,
    },
    global: {
      plugins: [createPinia(), router, [VueQueryPlugin, { queryClient }]],
      stubs: {
        ...shadcnStubs,
        Button: {
          template: '<button :disabled="disabled"><slot /></button>',
          props: ['disabled', 'variant', 'size'],
        },
        DropdownMenu: { template: '<div />' },
        Skeleton: { template: '<div data-testid="skeleton" />' },
        RefreshButton: {
          template: '<button @click="$emit(\'refresh\')">Refresh</button>',
          props: ['fetching'],
          emits: ['refresh'],
        },
        Dialog: { template: '<div v-if="open" role="dialog"><slot /></div>', props: ['open'], emits: ['update:open'] },
        DialogContent: { template: '<div><slot /></div>' },
        DialogHeader: { template: '<div><slot /></div>' },
        DialogTitle: { template: '<div><slot /></div>' },
        DialogDescription: { template: '<p><slot /></p>' },
      },
    },
  })
}

describe('ImageListView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    mockGetStats.mockResolvedValue(ok({ total_images: 9, total_posters: 7 }))
  })

  it('shows skeletons while loading', () => {
    const mocks = makeMocks()
    mocks.listFn.mockReturnValue(new Promise(() => {}))
    const wrapper = mountView(mocks)
    expect(wrapper.findAll('[data-testid="skeleton"]').length).toBeGreaterThan(0)
  })

  it('renders list with parsed cache keys', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    expect(wrapper.text()).toContain('imdb')
    expect(wrapper.text()).toContain('tt0111161')
    expect(wrapper.text()).toContain('tmdb')
    expect(wrapper.text()).toContain('550')
    expect(wrapper.text()).toContain('1994-09-23')
  })

  it('shows empty state when no items', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ items: [], total: 0, page: 1, page_size: 50 }),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    expect(wrapper.text()).toContain('No posters cached yet.')
  })

  it('shows total count and pagination info', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    expect(wrapper.text()).toContain('1 to 2 of 2 posters')
    expect(wrapper.get('[data-testid="cached-total"]').text()).toBe('2 cached')
    expect(wrapper.text()).toContain('Page 1 of 1')
  })

  it('groups the digits of large totals', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1@i.zm'], 1800600, 36012)))
    const router = makeRouter()
    await router.push('/?page=36012')
    const wrapper = mountView(mocks, 'poster', router)
    await flushPromises()
    const pagination = wrapper.get('nav').text()
    expect(pagination).toContain('1,800,551 to 1,800,551 of 1,800,600 posters')
    expect(pagination).toContain('Page 36,012 of 36,012')
  })

  it('has a refresh button', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    const refreshButton = wrapper.findAll('button').find((b) => b.text().includes('Refresh'))
    expect(refreshButton).toBeDefined()

    // The counts in the sidebar are shared and cached; Refresh renews them too.
    mocks.listFn.mockClear()
    mockGetStats.mockClear()
    await refreshButton!.trigger('click')
    await flushPromises()
    expect(mocks.listFn).toHaveBeenCalledTimes(1)
    expect(mockGetStats).toHaveBeenCalledTimes(1)
  })

  it('has a fetch button', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    const fetchButton = wrapper.findAll('button').find((b) => b.text().includes('Fetch'))
    expect(fetchButton).toBeDefined()
  })

  it('opens fetch modal when fetch button is clicked', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    // Modal content should not be visible initially
    expect(wrapper.text()).not.toContain('ID value')

    const fetchButton = wrapper.findAll('button').find((b) => b.text().includes('Fetch'))
    await fetchButton!.trigger('click')
    await flushPromises()

    const dialog = wrapper.get('[role="dialog"]')
    expect(dialog.text()).toContain('Fetch poster')
    expect(dialog.text()).toContain('ID type')
    expect(dialog.text()).toContain('ID value')
  })

  it('calls fetchFn on form submit', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve(sampleResponse),
    })
    mocks.fetchFn.mockResolvedValue({
      ok: true,
      blob: () => Promise.resolve(new Blob()),
    })
    mocks.imageFn.mockResolvedValue({
      ok: true,
      blob: () => Promise.resolve(new Blob()),
    })

    const wrapper = mountView(mocks)
    await flushPromises()

    // Open modal
    const fetchButton = wrapper.findAll('button').find((b) => b.text().includes('Fetch'))
    await fetchButton!.trigger('click')
    await flushPromises()

    // Fill in ID value
    const input = wrapper.find('#fetch-id-value')
    await input.setValue('tt0111161')
    await flushPromises()

    // Submit form
    const form = wrapper.find('form')
    await form.trigger('submit')
    await flushPromises()

    expect(mocks.fetchFn).toHaveBeenCalledWith('imdb', 'tt0111161')
  })

  async function openPurgeDialog(mocks: ReturnType<typeof makeMocks>) {
    mocks.listFn.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({
        items: [{ cache_key: 'imdb/tt0111161_t_de@imc', release_date: null, created_at: 1710000000, updated_at: 1710000000 }],
        total: 1,
        page: 1,
        page_size: 50,
      }),
    })
    mocks.deleteFn.mockResolvedValue({ ok: true, json: () => Promise.resolve({ ok: true }) })

    const wrapper = mountView(mocks)
    await flushPromises()

    // Confirm dialog is not shown until the row's purge button is clicked.
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false)

    const purgeButton = wrapper.findAll('button').find((b) => b.attributes('aria-label') === 'Purge poster')
    expect(purgeButton).toBeDefined()
    await purgeButton!.trigger('click')
    await flushPromises()

    expect(wrapper.get('[role="dialog"]').text()).toContain('Purge poster')
    return wrapper
  }

  it('purges the whole title via the "Entire title" button (bare title id)', async () => {
    const mocks = makeMocks()
    const wrapper = await openPurgeDialog(mocks)

    const titleButton = wrapper.findAll('button').find((b) => b.text().trim() === 'Entire title')
    await titleButton!.trigger('click')
    await flushPromises()

    // The full cache value carries a variant + ratings suffix; the title purge
    // targets the bare title id.
    expect(mocks.deleteFn).toHaveBeenCalledWith('imdb', 'tt0111161', 'title')
  })

  it('purges a single variant via the "This variant" button (full cache value)', async () => {
    const mocks = makeMocks()
    const wrapper = await openPurgeDialog(mocks)

    const variantButton = wrapper.findAll('button').find((b) => b.text().trim() === 'This variant')
    await variantButton!.trigger('click')
    await flushPromises()

    expect(mocks.deleteFn).toHaveBeenCalledWith('imdb', 'tt0111161_t_de@imc', 'variant')
  })

  it('clears every image of the kind via the header "Clear" button', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleResponse) })
    mocks.clearAllFn.mockResolvedValue({ ok: true, json: () => Promise.resolve({ ok: true, meta_deleted: 2 }) })

    const wrapper = mountView(mocks)
    await flushPromises()

    // The header button opens the confirm dialog (which adds a second "Clear posters" button).
    const trigger = wrapper.findAll('button').find((b) => b.text().trim() === 'Clear posters')
    expect(trigger).toBeDefined()
    await trigger!.trigger('click')
    await flushPromises()

    const confirmButtons = wrapper.findAll('button').filter((b) => b.text().trim() === 'Clear posters')
    expect(confirmButtons.length).toBe(2)
    await confirmButtons[confirmButtons.length - 1]!.trigger('click')
    await flushPromises()

    expect(mocks.clearAllFn).toHaveBeenCalledTimes(1)
    expect(wrapper.text()).toContain('Cleared 2 cached posters')
  })

  it('uses the singular noun when one image is cleared', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleResponse) })
    mocks.clearAllFn.mockResolvedValue({ ok: true, json: () => Promise.resolve({ ok: true, meta_deleted: 1 }) })

    const wrapper = mountView(mocks)
    await flushPromises()
    await wrapper.findAll('button').find((b) => b.text().trim() === 'Clear posters')!.trigger('click')
    await flushPromises()
    const confirm = wrapper.findAll('button').filter((b) => b.text().trim() === 'Clear posters')
    await confirm[confirm.length - 1]!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Cleared 1 cached poster.')
  })

  it('shows an error and keeps the dialog open when clear fails', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue({ ok: true, json: () => Promise.resolve(sampleResponse) })
    mocks.clearAllFn.mockResolvedValue({ ok: false, status: 500, json: () => Promise.resolve({ error: 'boom' }) })

    const wrapper = mountView(mocks)
    await flushPromises()
    await wrapper.findAll('button').find((b) => b.text().trim() === 'Clear posters')!.trigger('click')
    await flushPromises()
    const confirm = wrapper.findAll('button').filter((b) => b.text().trim() === 'Clear posters')
    await confirm[confirm.length - 1]!.trigger('click')
    await flushPromises()

    expect(mocks.clearAllFn).toHaveBeenCalledTimes(1)
    expect(wrapper.text()).toContain('boom. The server may still be clearing. Refresh later')
    // Dialog stays open (the confirm button is still present).
    expect(wrapper.findAll('button').filter((b) => b.text().trim() === 'Clear posters').length).toBe(2)
  })

  const button = (wrapper: ReturnType<typeof mountView>, text: string) =>
    wrapper.findAll('button').find((b) => b.text().trim() === text || b.attributes('aria-label') === text)!
  const pick = async (wrapper: ReturnType<typeof mountView>, name: string) => {
    await wrapper.get(`[aria-label="${name}"]`).setValue(true)
  }

  describe('states', () => {
    it('tells an empty cache from filters without matches, and clears the filters', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list([])))
      const router = makeRouter()
      await router.push('/?q=tt9&size=large&sort=created')
      const wrapper = mountView(mocks, 'poster', router)
      await flushPromises()

      expect(wrapper.text()).toContain('No posters match these filters.')
      expect(wrapper.text()).not.toContain('No posters cached yet.')
      // The header still counts everything, from the stats.
      expect(wrapper.get('[data-testid="cached-total"]').text()).toBe('7 cached')

      await button(wrapper, 'Clear filters').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ sort: 'created' })
      expect(wrapper.text()).toContain('No posters cached yet.')
    })

    it('shows an error with a retry', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(failure(500, 'boom'))
      const wrapper = mountView(mocks)
      await flushPromises()
      expect(wrapper.text()).toContain('Could not load posters.')

      mocks.listFn.mockResolvedValue(ok(sampleResponse))
      await button(wrapper, 'Try again').trigger('click')
      await flushPromises()
      expect(wrapper.text()).toContain('tt0111161')
      expect(wrapper.text()).not.toContain('Could not load posters.')
    })

    it('shows badge and size facts from the key, and a dash when unknown', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1@ilr.pbc.sh.lo.dd.bm.shr.bgd.zl', 'imdb/tt2'])))
      const wrapper = mountView(mocks)
      await flushPromises()

      const [known, unknown] = wrapper.findAll('tbody tr')
      expect(known!.text()).toContain('Official, bottom center, 3 ratings')
      expect(known!.text()).toContain('1280 px wide')
      const cells = unknown!.findAll('td').map((td) => td.text())
      expect(cells[4]).toBe('—')
      expect(cells[5]).toBe('—')
    })
  })

  describe('URL state', () => {
    it('sends the filters from the URL and ignores invalid ones', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'], 120, 2)))
      const router = makeRouter()
      await router.push('/?page=2&q=tt1&id_type=imdb&size=small&updated_within=8&sort=release_date&order=asc')
      mountView(mocks, 'poster', router)
      await flushPromises()

      // Posters have no small size, 8 days isn't a choice, and release dates can't be sorted by.
      expect(mocks.listFn).toHaveBeenCalledTimes(1)
      expect(mocks.listFn).toHaveBeenCalledWith({
        page: 2,
        page_size: 50,
        q: 'tt1',
        id_type: 'imdb',
        size: undefined,
        updated_within: undefined,
        sort: 'updated',
        order: 'asc',
      })
    })

    it('offers only the sizes of the kind', async () => {
      const sizes = async (kind: Kind) => {
        const mocks = makeMocks()
        mocks.listFn.mockResolvedValue(ok(list([])))
        const wrapper = mountView(mocks, kind)
        await flushPromises()
        return wrapper.get('[data-testid="filter-size"]').element.parentElement!.textContent
      }
      expect(await sizes('logo')).not.toContain('Small')
      expect(await sizes('episode')).toContain('Small')
    })

    it('goes back to page 1 on a filter change, and back again with history', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'], 120)))
      const router = makeRouter()
      await router.push('/?page=2')
      const wrapper = mountView(mocks, 'poster', router)
      await flushPromises()

      wrapper.getComponent({ name: 'FilterFields' }).vm.$emit('change', { idType: 'tmdb' })
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ id_type: 'tmdb' })
      expect(mocks.listFn).toHaveBeenLastCalledWith(expect.objectContaining({ page: 1, id_type: 'tmdb' }))

      router.back()
      await vi.waitFor(() => expect(router.currentRoute.value.query).toEqual({ page: '2' }))
      await flushPromises()
      expect(wrapper.text()).toContain('Page 2 of 3')
    })

    it('keeps the current rows up while the next page loads', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValueOnce(ok(list(['imdb/tt1'], 120)))
      const wrapper = mountView(mocks)
      await flushPromises()

      let resolve!: (v: unknown) => void
      mocks.listFn.mockReturnValueOnce(new Promise((r) => (resolve = r)))
      await button(wrapper, 'Next page').trigger('click')
      await flushPromises()
      expect(wrapper.text()).toContain('tt1')
      expect(wrapper.get('[data-testid="image-rows"]').attributes('aria-busy')).toBe('true')

      resolve(ok(list(['imdb/tt2'], 120, 2)))
      await flushPromises()
      expect(wrapper.text()).toContain('tt2')
      expect(wrapper.text()).toContain('51 to 51 of 120 posters')
    })

    it('steps back when the page no longer exists', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list([], 50, 3)))
      const router = makeRouter()
      await router.push('/?page=3')
      mountView(mocks, 'poster', router)
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({})
    })

    describe('when an action also changes the page', () => {
      async function mountPage2(keys: string[], total: number) {
        const mocks = makeMocks()
        mocks.listFn.mockResolvedValue(ok(list(keys, total, 2)))
        const router = makeRouter()
        await router.push('/?page=2')
        const wrapper = mountView(mocks, 'poster', router)
        await flushPromises()
        return { mocks, router, wrapper }
      }

      it('still says what was cleared', async () => {
        const { mocks, router, wrapper } = await mountPage2(['imdb/tt1@i.zm'], 51)
        mocks.clearAllFn.mockResolvedValue(ok({ meta_deleted: 51 }))
        await button(wrapper, 'Clear posters').trigger('click')
        await wrapper.get('[role="dialog"]').findAll('button').find((b) => b.text() === 'Clear posters')!.trigger('click')
        await flushPromises()
        expect(router.currentRoute.value.query).toEqual({})
        expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Cleared 51 cached posters.')

        wrapper.getComponent({ name: 'FilterFields' }).vm.$emit('change', { idType: 'tmdb' })
        await flushPromises()
        expect(wrapper.get('[data-testid="list-message"]').text()).toBe('')
      })

      it('still says what was purged from the last page', async () => {
        const { mocks, router, wrapper } = await mountPage2(['imdb/tt1@i.zm'], 51)
        mocks.deleteFn.mockResolvedValue(ok({ ok: true }))
        mocks.listFn.mockResolvedValue(ok(list([], 50, 2)))
        await button(wrapper, 'Purge poster').trigger('click')
        await button(wrapper, 'This variant').trigger('click')
        await flushPromises()
        expect(router.currentRoute.value.query).toEqual({})
        expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Purged one poster of tt1.')
      })
    })

    it('sorts by a column header and flips the direction', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'])))
      const router = makeRouter()
      const wrapper = mountView(mocks, 'poster', router)
      await flushPromises()
      expect(wrapper.get('th[aria-sort]').attributes('aria-sort')).toBe('descending')

      await button(wrapper, 'Created').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ sort: 'created' })
      await button(wrapper, 'Created').trigger('click')
      await flushPromises()
      expect(router.currentRoute.value.query).toEqual({ sort: 'created', order: 'asc' })
    })

    it('switches to a grid for any kind', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'])))
      const router = makeRouter()
      const wrapper = mountView(mocks, 'logo', router)
      await flushPromises()
      await wrapper.get('[data-testid="view-grid"]').trigger('click')
      await flushPromises()

      expect(router.currentRoute.value.query).toEqual({ view: 'grid' })
      expect(wrapper.find('table').exists()).toBe(false)
      expect(wrapper.find('[aria-label="View logo tt1"]').exists()).toBe(true)
      expect(mocks.listFn).toHaveBeenCalledTimes(1)
    })

    it('does not reload the list while another page is opening', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'], 120, 2)))
      const router = makeRouter()
      await router.push('/?page=2')
      mountView(mocks, 'poster', router)
      await flushPromises()
      await router.push('/other')
      await flushPromises()
      expect(mocks.listFn).toHaveBeenCalledTimes(1)
    })

    // The router accepts these, then writes the path its own way on the first change.
    it.each(['/admin/posters/', '/admin/Posters'])('keeps working when opened as %s', async (path) => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'], 250, 3)))
      const router = makeRouter()
      await router.push(`${path}?page=3`)
      const wrapper = mountView(mocks, 'poster', router)
      await flushPromises()

      for (const page of [4, 5]) {
        await button(wrapper, 'Next page').trigger('click')
        await flushPromises()
        expect(router.currentRoute.value.fullPath).toBe(`/admin/posters?page=${page}`)
        expect(mocks.listFn).toHaveBeenLastCalledWith(expect.objectContaining({ page }))
      }
    })
  })

  describe('search', () => {
    beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] }))
    afterEach(() => vi.useRealTimers())

    it('waits for a pause in typing', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1'])))
      const router = makeRouter()
      const wrapper = mountView(mocks, 'poster', router)
      await vi.runAllTimersAsync()

      const input = wrapper.get('[data-testid="image-search"]')
      await input.setValue('tt0')
      await vi.advanceTimersByTimeAsync(200)
      await input.setValue('tt01 ')
      await vi.advanceTimersByTimeAsync(200)
      expect(router.currentRoute.value.query).toEqual({})
      await vi.advanceTimersByTimeAsync(200)

      expect(router.currentRoute.value.query).toEqual({ q: 'tt01' })
      expect(mocks.listFn).toHaveBeenCalledTimes(2)
      expect(mocks.listFn).toHaveBeenLastCalledWith(expect.objectContaining({ q: 'tt01' }))
    })

    it('clearing the filters also drops a search that is still pending', async () => {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list([])))
      const router = makeRouter()
      await router.push('/?id_type=tmdb')
      const wrapper = mountView(mocks, 'poster', router)
      await vi.runAllTimersAsync()

      const input = wrapper.get<HTMLInputElement>('[data-testid="image-search"]')
      await input.setValue('tt01')
      await wrapper.findAll('button').find((b) => b.text() === 'Clear filters')!.trigger('click')
      await vi.runAllTimersAsync()
      expect(router.currentRoute.value.query).toEqual({})
      expect(input.element.value).toBe('')
    })
  })

  describe('selection', () => {
    const three = ['imdb/tt1@i.zm', 'imdb/tt1@ir.zl', 'tmdb/movie-2@i.zm']

    async function mountSelected(names: string[], keys = three) {
      const mocks = makeMocks()
      mocks.listFn.mockResolvedValue(ok(list(keys, 120)))
      mocks.deleteFn.mockResolvedValue(ok({ ok: true }))
      mocks.fetchFn.mockResolvedValue({ ok: true })
      const wrapper = mountView(mocks)
      await flushPromises()
      for (const name of names) await pick(wrapper, name)
      return { mocks, wrapper }
    }
    const dialogButton = (wrapper: ReturnType<typeof mountView>, start: string) =>
      wrapper.get('[role="dialog"]').findAll('button').find((b) => b.text().startsWith(start))!

    it('counts the selection and clears it when the page changes', async () => {
      const { wrapper } = await mountSelected(['Select movie-2'])
      expect(wrapper.get('[data-testid="bulk-bar"]').text()).toContain('1 selected')
      expect(wrapper.getComponent({ name: 'ImageTable' }).props('allState')).toBe('indeterminate')

      // The checkbox stub can't show "indeterminate", so go through the event.
      wrapper.getComponent({ name: 'ImageTable' }).vm.$emit('toggleAll', true)
      await flushPromises()
      expect(wrapper.get('[data-testid="bulk-bar"]').text()).toContain('3 selected')
      expect(wrapper.getComponent({ name: 'ImageTable' }).props('allState')).toBe(true)

      await button(wrapper, 'Next page').trigger('click')
      await flushPromises()
      expect(wrapper.find('[data-testid="bulk-bar"]').exists()).toBe(false)
    })

    it('purges exactly the selected variants', async () => {
      const { mocks, wrapper } = await mountSelected(['Select all on this page'])
      await button(wrapper, 'Purge').trigger('click')
      expect(wrapper.get('[role="dialog"]').text()).toContain('exactly the 3 variants you selected, from 2 titles')
      mockGetStats.mockClear()
      await dialogButton(wrapper, 'Purge 3').trigger('click')
      await flushPromises()

      expect(mocks.deleteFn.mock.calls).toEqual([
        ['imdb', 'tt1@i.zm', 'variant'],
        ['imdb', 'tt1@ir.zl', 'variant'],
        ['tmdb', 'movie-2@i.zm', 'variant'],
      ])
      expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Purged 3 posters.')
      expect(wrapper.find('[data-testid="bulk-bar"]').exists()).toBe(false)
      expect(mockGetStats).toHaveBeenCalled()
    })

    it('refetches each title once: purge, then fetch', async () => {
      const { mocks, wrapper } = await mountSelected(['Select all on this page'])
      await button(wrapper, 'Refetch').trigger('click')
      const text = wrapper.get('[role="dialog"]').text()
      expect(text).toContain('removes every cached poster of these 2 titles')
      expect(text).toContain('global default settings')
      await dialogButton(wrapper, 'Refetch').trigger('click')
      await flushPromises()

      expect(mocks.deleteFn.mock.calls).toEqual([
        ['imdb', 'tt1', 'title'],
        ['tmdb', 'movie-2', 'title'],
      ])
      expect(mocks.fetchFn.mock.calls).toEqual([
        ['imdb', 'tt1'],
        ['tmdb', 'movie-2'],
      ])
      expect(mocks.deleteFn.mock.invocationCallOrder[0]).toBeLessThan(mocks.fetchFn.mock.invocationCallOrder[0]!)
      expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Refetched 2 titles.')
    })

    it('keeps the selection when a single row is refetched', async () => {
      const { wrapper } = await mountSelected(['Select movie-2'])
      wrapper.getComponent({ name: 'ImageTable' }).vm.$emit('refetch', wrapper.getComponent({ name: 'ImageTable' }).props('rows')[0])
      await flushPromises()
      await dialogButton(wrapper, 'Refetch').trigger('click')
      await flushPromises()
      expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Refetched imdb/tt1.')
      expect(wrapper.get('[data-testid="bulk-bar"]').text()).toContain('1 selected')
    })

    it('reports failed purges and failed fetches apart, per title', async () => {
      const { mocks, wrapper } = await mountSelected(['Select all on this page'])
      mocks.deleteFn.mockImplementation((type: string) =>
        Promise.resolve(type === 'imdb' ? failure(409, 'disk is read-only') : ok({ ok: true })),
      )
      mocks.fetchFn.mockResolvedValue(failure(404, 'not on TMDB'))
      await button(wrapper, 'Refetch').trigger('click')
      await dialogButton(wrapper, 'Refetch').trigger('click')
      await flushPromises()

      // No fetch after a failed purge.
      expect(mocks.fetchFn).toHaveBeenCalledTimes(1)
      expect(wrapper.get('[role="dialog"]').text()).toContain('Refetched 0 of 2.')
      const [purge, fetch] = wrapper.findAll('[data-testid="bulk-failures"] li').map((li) => li.text())
      expect(purge).toContain('imdb/tt1')
      expect(purge).toContain('nothing changed: disk is read-only')
      expect(fetch).toContain('tmdb/movie-2')
      expect(fetch).toContain('Purged, but the new poster could not be fetched: not on TMDB')
    })

    it.each([
      ['no answer', () => Promise.reject(new TypeError('Failed to fetch')), 'Failed to fetch'],
      ['a proxy timeout', () => Promise.resolve(failure(504, 'timed out')), 'timed out'],
    ])('does not claim to know the result of a purge with %s', async (_, purge, reason) => {
      const { mocks, wrapper } = await mountSelected(['Select movie-2'])
      mocks.deleteFn.mockImplementation(purge)
      await button(wrapper, 'Refetch').trigger('click')
      await dialogButton(wrapper, 'Refetch').trigger('click')
      await flushPromises()
      const text = wrapper.get('[data-testid="bulk-failures"]').text()
      expect(text).toContain(`Not known whether it was purged, and no new poster was fetched: ${reason}`)
      expect(text).not.toContain('nothing changed')
      expect(mocks.fetchFn).not.toHaveBeenCalled()
    })

    it('retries failed titles, even those gone from the list, and keeps only what is not done selected', async () => {
      const { mocks, wrapper } = await mountSelected(['Select all on this page'], [...three, 'tvdb/3@i.zm'])
      mocks.fetchFn.mockImplementation((type: string) =>
        Promise.resolve(type === 'tmdb' ? failure(500, 'busy') : { ok: true }),
      )
      const selected = () => wrapper.getComponent({ name: 'ImageTable' }).props('selectedKeys')
      await button(wrapper, 'Refetch').trigger('click')
      await dialogButton(wrapper, 'Refetch').trigger('click')
      // The failed title is purged; the others are there again.
      await flushPromises()
      expect(wrapper.get('[role="dialog"]').text()).toContain('Refetched 2 of 3.')
      expect([...selected()]).toEqual(['tmdb/movie-2@i.zm'])

      mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1@i.zm', 'tvdb/3@i.zm'], 119)))
      mocks.deleteFn.mockClear()
      await dialogButton(wrapper, 'Retry 1 failed').trigger('click')
      await flushPromises()
      expect(wrapper.get('[role="dialog"]').text()).toContain('Refetched 2 of 3.')
      expect(wrapper.find('[data-testid="bulk-bar"]').exists()).toBe(false)

      mocks.fetchFn.mockResolvedValue({ ok: true })
      await dialogButton(wrapper, 'Retry 1 failed').trigger('click')
      await flushPromises()
      expect(mocks.deleteFn.mock.calls).toEqual([
        ['tmdb', 'movie-2', 'title'],
        ['tmdb', 'movie-2', 'title'],
      ])
      expect(wrapper.find('[role="dialog"]').exists()).toBe(false)
      expect(wrapper.get('[data-testid="list-message"]').text()).toBe('Refetched 3 titles.')
    })

    it('warns before leaving only while it runs, and keeps the rest selected when stopped', async () => {
      const keys = [1, 2, 3, 4, 5].map((n) => `imdb/tt${n}@i.zm`)
      const { mocks, wrapper } = await mountSelected(['Select all on this page'], keys)
      const leavingIsFine = () => window.dispatchEvent(new Event('beforeunload', { cancelable: true }))
      const purges: (() => void)[] = []
      mocks.deleteFn.mockImplementation(() => new Promise((resolve) => purges.push(() => resolve(ok({})))))
      await button(wrapper, 'Refetch').trigger('click')
      expect(leavingIsFine()).toBe(true)
      await dialogButton(wrapper, 'Refetch').trigger('click')
      expect(leavingIsFine()).toBe(false)

      await dialogButton(wrapper, 'Stop').trigger('click')
      purges.forEach((finish) => finish())
      await flushPromises()
      expect(leavingIsFine()).toBe(true)
      expect(wrapper.get('[role="dialog"]').text()).toContain('Refetched 3 of 5. 2 not started and left as they were.')
      expect(dialogButton(wrapper, 'Retry')).toBeUndefined()
      expect([...wrapper.getComponent({ name: 'ImageTable' }).props('selectedKeys')]).toEqual(keys.slice(3))
    })

    it('leaves titles alone that the server could not fetch again', async () => {
      const { mocks, wrapper } = await mountSelected(['Select 550'], ['tmdb/550'])
      await button(wrapper, 'Refetch').trigger('click')
      expect(wrapper.get('[role="dialog"]').text()).toContain("The server can't fetch posters by this ID")
      expect(dialogButton(wrapper, 'Refetch')).toBeUndefined()
      expect(mocks.deleteFn).not.toHaveBeenCalled()
    })
  })

  it('encodes a typed ID and shows the server error', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue(ok(sampleResponse))
    mocks.fetchFn.mockResolvedValue(failure(400, 'invalid id value'))
    const wrapper = mountView(mocks)
    await flushPromises()
    await button(wrapper, 'Fetch poster').trigger('click')
    await wrapper.get('#fetch-id-value').setValue(' a/b?c ')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(mocks.fetchFn).toHaveBeenCalledWith('imdb', 'a%2Fb%3Fc')
    expect(wrapper.get('[role="dialog"]').text()).toContain('invalid id value')
  })

  it('previews a row by its key', async () => {
    const mocks = makeMocks()
    mocks.listFn.mockResolvedValue(ok(list(['imdb/tt1@i.zm'])))
    mocks.imageFn.mockResolvedValue(new Response(null, { status: 404 }))
    const wrapper = mountView(mocks)
    await flushPromises()
    await button(wrapper, 'View poster').trigger('click')
    await flushPromises()
    expect(mocks.imageFn).toHaveBeenCalledWith('imdb/tt1%40i.zm')
    expect(wrapper.get('[role="dialog"]').text()).toContain('This poster is not stored on the server.')
  })

  it.each([
    ['', 'View poster'],
    ['?view=grid', 'View poster tt1'],
  ])('loads an image that is not in memory by itself, and again when opened (%s)', async (query, label) => {
    const mocks = makeMocks()
    const response = list(['imdb/tt1@i.zm'])
    mocks.listFn.mockResolvedValue(ok({ ...response, items: [{ ...response.items[0], in_memory: false }] }))
    mocks.imageFn.mockResolvedValue({
      ok: false,
      status: 404,
      headers: new Headers(),
      json: async () => ({ external_cache_only: true, cdn_url: null, created_at: null }),
    })
    mocks.renderFn.mockResolvedValue({ ok: false, status: 400, json: async () => ({ error: 'too old to make again' }) })
    const router = makeRouter()
    await router.push(`/admin/posters${query}`)
    const wrapper = mountView(mocks, 'poster', router)
    await flushPromises()
    expect(mocks.thumbFn).not.toHaveBeenCalled()
    expect(mocks.renderFn.mock.calls).toEqual([['imdb/tt1%40i.zm']])
    expect(wrapper.find('[data-testid="thumb-missing"]').exists()).toBe(true)

    await button(wrapper, label).trigger('click')
    await flushPromises()
    expect(mocks.renderFn.mock.calls).toEqual([['imdb/tt1%40i.zm'], ['imdb/tt1%40i.zm']])
    expect(wrapper.get('[role="dialog"]').text()).toContain('too old to make again')
  })

  it.each(['', '?view=grid'])('tries failed thumbnails again on Refresh, also when the list is the same (%s)', async (query) => {
    const mocks = makeMocks()
    mocks.listFn.mockImplementation(async () => ok(list(['imdb/tt1@i.zm'])))
    const router = makeRouter()
    await router.push(`/admin/posters${query}`)
    const wrapper = mountView(mocks, 'poster', router)
    await flushPromises()
    expect(mocks.thumbFn).toHaveBeenCalledTimes(1)

    const now = vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 1000)
    await button(wrapper, 'Refresh').trigger('click')
    await flushPromises()
    now.mockRestore()
    expect(mocks.listFn).toHaveBeenCalledTimes(2)
    expect(mocks.thumbFn).toHaveBeenCalledTimes(2)
  })
})
