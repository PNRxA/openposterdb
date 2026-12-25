import { describe, it, expect, vi, beforeEach, afterEach, type Mock } from 'vitest'
import { mount, flushPromises, type VueWrapper } from '@vue/test-utils'
import RenderSettingsForm from '@/components/RenderSettingsForm.vue'
import type { RenderSettings, SettingsTab } from '@/components/settings/model'
import { shadcnStubs } from '@/__tests__/stubs'

vi.mock('@/lib/api', () => ({}))

const { Select, SelectTrigger, SelectValue, SelectItem } = shadcnStubs
const SelectContent = { ...shadcnStubs.SelectContent, inheritAttrs: false }
const stubs = { Select, SelectTrigger, SelectValue, SelectContent, SelectItem }

const defaultSettings: RenderSettings = {
  image_source: 't',
  lang: 'en',
  textless: false,
  fanart_available: true,
  ratings_limit: 3,
  ratings_order: 'mal,imdb,lb,rt,rta,mc,tmdb,trakt',
  ratings_exclude: '',
  poster_position: 'bc',
  logo_ratings_limit: 3,
  backdrop_ratings_limit: 3,
  poster_badge_style: 'h',
  logo_badge_style: 'h',
  backdrop_badge_style: 'v',
  poster_label_style: 'i',
  logo_label_style: 'i',
  backdrop_label_style: 'i',
  poster_badge_direction: 'd',
  poster_badge_split: false,
  poster_fit: 'native',
  poster_badge_size: 'm',
  logo_badge_size: 'm',
  backdrop_badge_size: 'm',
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
  poster_badge_shape: 'r',
  logo_badge_shape: 'r',
  backdrop_badge_shape: 'r',
  episode_badge_shape: 'r',
  poster_badge_background: 'd',
  logo_badge_background: 'd',
  backdrop_badge_background: 'd',
  episode_badge_background: 'd',
  poster_font_size: 'm',
  logo_font_size: 'm',
  backdrop_font_size: 'm',
  episode_font_size: 'm',
  letterboxd_ten_point: false,
}

function makeFetchPreview() {
  return vi.fn().mockResolvedValue({
    ok: true,
    blob: () => Promise.resolve(new Blob(['fake-jpeg'], { type: 'image/jpeg' })),
  })
}

/** The last positional argument of a mock call (the Letterboxd scale for preview fetchers). */
function lastArg(call: unknown[]): unknown {
  return call[call.length - 1]
}

/** The font size comes right before the Letterboxd scale. */
function fontSizeArg(call: unknown[]): unknown {
  return call[call.length - 2]
}

type Props = InstanceType<typeof RenderSettingsForm>['$props']

/** Every type has a tab unless `props` leaves its fetcher out with `undefined`. */
function mountForm(
  overrides: Partial<RenderSettings> = {},
  props: Partial<Props> = {},
  slots: Record<string, string> = {},
) {
  const settings = { ...defaultSettings, ...overrides }
  return mount(RenderSettingsForm, {
    props: {
      settings,
      loadSettings: vi.fn().mockResolvedValue(settings),
      saveSettings: vi.fn(async (changes) => ({ ...settings, ...changes })),
      fetchPreview: makeFetchPreview(),
      fetchLogoPreview: makeFetchPreview(),
      fetchBackdropPreview: makeFetchPreview(),
      fetchEpisodePreview: makeFetchPreview(),
      ...props,
    },
    slots,
    global: { stubs },
  })
}

const byId = (wrapper: VueWrapper, id: string) => wrapper.find(`[data-testid="${id}"]`)
const isOn = (wrapper: VueWrapper, id: string) => byId(wrapper, id).attributes('aria-checked') === 'true'
const status = (wrapper: VueWrapper) => byId(wrapper, 'save-status')
const sourceOrder = (wrapper: VueWrapper) =>
  wrapper.findAll('[data-source]').map((row) => row.attributes('data-source'))

async function openTab(wrapper: VueWrapper, name: string) {
  const trigger = wrapper.findAll('[role="tab"]').find((t) => t.text() === name)
  await trigger!.trigger('mousedown', { button: 0 })
  await flushPromises()
}

/** A promise settled by the test. */
function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
}

describe('RenderSettingsForm', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    let n = 0
    URL.createObjectURL = vi.fn(() => `blob:preview-${++n}`)
    URL.revokeObjectURL = vi.fn()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  // --- Tabs ---

  it('has a tab per image type plus General', () => {
    const wrapper = mountForm()
    expect(wrapper.findAll('[role="tab"]').map((t) => t.text())).toEqual([
      'General', 'Poster', 'Logo', 'Backdrop', 'Episode',
    ])
  })

  it('leaves out the tab of a type without a preview fetcher', () => {
    const wrapper = mountForm({}, { fetchEpisodePreview: undefined })
    expect(wrapper.findAll('[role="tab"]').map((t) => t.text())).not.toContain('Episode')
  })

  it('shows the server slot on a Server tab of its own, without the preview', async () => {
    const wrapper = mountForm({}, { tab: 'server' }, { server: '<p>server things</p>' })
    expect(wrapper.text()).toContain('server things')
    expect(wrapper.find('img[alt="Poster preview"]').element.closest('aside')!.parentElement!.style.display).toBe('none')
  })

  it('reports the chosen tab', async () => {
    const wrapper = mountForm()
    await openTab(wrapper, 'Logo')
    expect(wrapper.emitted('update:tab')).toEqual([['logo']])
  })

  // --- Preview ---

  it('previews the poster on the General tab', async () => {
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({}, { fetchPreview })
    await flushPromises()

    expect(wrapper.find('img[alt="Poster preview"]').attributes('src')).toContain('blob:')
    expect(fetchPreview).toHaveBeenCalledExactlyOnceWith(3, 'mal,imdb,lb,rt,rta,mc,tmdb,trakt,mdblist,ebert', 'bc', 'h', 'i', 'd', 'm', '', false, 'r', 'd', 'native', 'm', false)
  })

  it('calls fetchPreview with correct params for custom settings', async () => {
    const fetchPreview = makeFetchPreview()
    mountForm({ ratings_limit: 5, ratings_order: 'imdb,rt,tmdb', poster_position: 'l', poster_badge_direction: 'v' }, { fetchPreview })
    await flushPromises()

    expect(fetchPreview).toHaveBeenCalledWith(5, expect.stringMatching(/^imdb,rt,tmdb,/), 'l', 'h', 'i', 'v', 'm', '', false, 'r', 'd', 'native', 'm', false)
  })

  it('refreshes the preview once, after a pause in the edits', async () => {
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({}, { fetchPreview, tab: 'poster' })
    await flushPromises()
    fetchPreview.mockClear()

    await byId(wrapper, 'ratings-limit-increase').trigger('click')
    vi.advanceTimersByTime(300)
    await byId(wrapper, 'ratings-limit-increase').trigger('click')
    vi.advanceTimersByTime(300)
    await flushPromises()
    expect(fetchPreview).not.toHaveBeenCalled()

    vi.advanceTimersByTime(200)
    await flushPromises()
    expect(fetchPreview).toHaveBeenCalledExactlyOnceWith(5, expect.any(String), 'bc', 'h', 'i', 'd', 'm', '', false, 'r', 'd', 'native', 'm', false)
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:preview-1')
  })

  it('does not refresh the preview for a setting it does not show', async () => {
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({}, { fetchPreview })
    await flushPromises()
    fetchPreview.mockClear()

    await byId(wrapper, 'fanart').trigger('click')
    vi.advanceTimersByTime(1000)
    await flushPromises()
    expect(fetchPreview).not.toHaveBeenCalled()
  })

  it('shows a spinner until the image has been drawn', async () => {
    const wrapper = mountForm()
    const img = wrapper.find<HTMLImageElement>('img[alt="Poster preview"]')
    expect(wrapper.find('aside .animate-spin').exists()).toBe(true)
    expect(img.element.style.display).toBe('none')

    await flushPromises()
    await img.trigger('load')
    expect(wrapper.find('aside .animate-spin').exists()).toBe(false)
    expect(img.element.style.display).toBe('')
  })

  it.each([
    ['is refused', () => Promise.resolve({ ok: false })],
    ['throws', () => Promise.reject(new Error('Network error'))],
  ])('shows an error when the preview request %s', async (_, response) => {
    const wrapper = mountForm({}, { fetchPreview: vi.fn(response) as never })
    await flushPromises()

    expect(wrapper.find('aside [role="alert"]').text()).toBe('Failed to load the preview')
    expect(wrapper.find('aside .animate-spin').exists()).toBe(false)
  })

  it('ignores a preview that arrives after a newer one', async () => {
    const slow = deferred<unknown>()
    const fresh = await makeFetchPreview()()
    const fetchPreview = vi.fn().mockReturnValueOnce(slow.promise).mockResolvedValue(fresh)
    const wrapper = mountForm({}, { fetchPreview: fetchPreview as never, tab: 'poster' })

    await byId(wrapper, 'ratings-limit-increase').trigger('click')
    vi.advanceTimersByTime(500)
    await flushPromises()
    const img = wrapper.find('img[alt="Poster preview"]')
    expect(img.attributes('src')).toBe('blob:preview-1')

    slow.resolve({ ok: false })
    await flushPromises()
    expect(img.attributes('src')).toBe('blob:preview-1')
    expect(wrapper.find('aside [role="alert"]').exists()).toBe(false)
  })

  it('fetches each type when its tab opens, and not again until something it shows changes', async () => {
    const fetchPreview = makeFetchPreview()
    const fetchLogoPreview = makeFetchPreview()
    const wrapper = mountForm({}, { fetchPreview, fetchLogoPreview })
    await flushPromises()
    expect(fetchLogoPreview).not.toHaveBeenCalled()

    await openTab(wrapper, 'Logo')
    expect(fetchLogoPreview).toHaveBeenCalledTimes(1)
    await openTab(wrapper, 'Poster')
    await openTab(wrapper, 'Logo')
    expect(fetchPreview).toHaveBeenCalledTimes(1)
    expect(fetchLogoPreview).toHaveBeenCalledTimes(1)

    // The rating order is on the General tab but shows on every type.
    await openTab(wrapper, 'General')
    await wrapper.find('[aria-label="Move IMDb up"]').trigger('click')
    await openTab(wrapper, 'Logo')
    expect(fetchLogoPreview).toHaveBeenCalledTimes(2)
  })

  it('revokes the preview URLs when it goes away', async () => {
    const wrapper = mountForm()
    await flushPromises()
    await openTab(wrapper, 'Logo')
    wrapper.unmount()
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(2)
  })

  it.each([
    ['poster', 'fetchPreview', 'xl'],
    ['logo', 'fetchLogoPreview', 'l'],
    ['backdrop', 'fetchBackdropPreview', 's'],
    ['episode', 'fetchEpisodePreview', 'xs'],
  ] as const)('previews the %s with its own font size', async (tab, fetcher, size) => {
    const fetch = makeFetchPreview()
    mountForm(
      { poster_font_size: 'xl', logo_font_size: 'l', backdrop_font_size: 's', episode_font_size: 'xs' },
      { tab, [fetcher]: fetch },
    )
    await flushPromises()
    expect(fontSizeArg(fetch.mock.calls[0]!)).toBe(size)
  })

  it('passes the logo settings to fetchLogoPreview', async () => {
    const fetchLogoPreview = makeFetchPreview()
    mountForm(
      { logo_ratings_limit: 5, logo_badge_style: 'v', logo_label_style: 'o', logo_badge_size: 'l', logo_badge_shape: 's', logo_badge_background: 'n' },
      { fetchLogoPreview, tab: 'logo' },
    )
    await flushPromises()

    expect(fetchLogoPreview).toHaveBeenCalledWith(
      5, // logo_ratings_limit
      expect.any(String), // ratings_order
      'v', // logo_badge_style
      'o', // logo_label_style
      'l', // logo_badge_size
      '', // ratings_exclude
      's', // logo_badge_shape
      'n', // logo_badge_background
      'm', // logo_font_size
      false, // letterboxd_ten_point
    )
  })

  it('passes the backdrop settings to fetchBackdropPreview', async () => {
    const fetchBackdropPreview = makeFetchPreview()
    mountForm({ backdrop_edge_inset_x: 12, backdrop_edge_inset_y: 7 }, { fetchBackdropPreview, tab: 'backdrop' })
    await flushPromises()

    expect(fetchBackdropPreview).toHaveBeenCalledWith(
      3, // backdrop_ratings_limit
      expect.any(String), // ratings_order
      'v', // backdrop_badge_style
      'i', // backdrop_label_style
      'm', // backdrop_badge_size
      'tr', // backdrop_position
      'v', // backdrop_badge_direction
      '', // ratings_exclude
      'r', // backdrop_badge_shape
      'd', // backdrop_badge_background
      12, // backdrop_edge_inset_x
      7, // backdrop_edge_inset_y
      'm', // backdrop_font_size
      false, // letterboxd_ten_point
    )
  })

  it('passes the episode settings to fetchEpisodePreview', async () => {
    const fetchEpisodePreview = makeFetchPreview()
    mountForm({}, { fetchEpisodePreview, tab: 'episode' })
    await flushPromises()

    expect(fetchEpisodePreview).toHaveBeenCalledWith(
      1, // episode_ratings_limit
      expect.any(String), // ratings_order
      'v', // episode_badge_style
      'o', // episode_label_style
      'l', // episode_badge_size
      'tr', // episode_position
      'v', // episode_badge_direction
      false, // episode_blur
      '', // ratings_exclude
      'r', // episode_badge_shape
      'd', // episode_badge_background
      'm', // episode_font_size
      false, // letterboxd_ten_point
    )
  })

  // --- General ---

  it.each([true, false])('offers Fanart.tv only when available (%s)', (fanart_available) => {
    expect(byId(mountForm({ fanart_available }), 'fanart').exists()).toBe(fanart_available)
  })

  it('switches Fanart.tv on when it is the source', () => {
    expect(isOn(mountForm({ image_source: 'f' }), 'fanart')).toBe(true)
    expect(isOn(mountForm({ image_source: 't' }), 'fanart')).toBe(false)
  })

  it('language and textless are always enabled regardless of Fanart.tv', async () => {
    const wrapper = mountForm({ image_source: 't' })
    expect(byId(wrapper, 'lang-select').attributes('disabled')).toBeUndefined()
    await openTab(wrapper, 'Poster')
    expect(byId(wrapper, 'textless').attributes('disabled')).toBeUndefined()
  })

  it('defaults language to en when lang is empty', async () => {
    const wrapper = mountForm({ image_source: 'f', lang: '' }, { tab: 'poster' })
    await byId(wrapper, 'textless').trigger('click')
    await flushPromises()

    expect(wrapper.props('saveSettings')).toHaveBeenCalledWith({ textless: true })
    expect(byId(wrapper, 'lang-select').exists()).toBe(false)
    await openTab(wrapper, 'General')
    expect(wrapper.findComponent(Select).props('modelValue')).toBe('en')
  })

  it('has a switch for every rating source, off for the excluded ones', () => {
    const wrapper = mountForm({ ratings_exclude: 'rt' })
    for (const key of ['imdb', 'tmdb', 'rt', 'rta', 'mc', 'trakt', 'lb', 'mal', 'mdblist', 'ebert']) {
      expect(isOn(wrapper, `source-${key}`)).toBe(key !== 'rt')
    }
  })

  it('switching a source off auto-saves ratings_exclude', async () => {
    const wrapper = mountForm()
    await byId(wrapper, 'source-rt').trigger('click')
    await flushPromises()

    expect(wrapper.props('saveSettings')).toHaveBeenCalledWith({ ratings_exclude: 'rt' })
  })

  it('moving a source auto-saves ratings_order', async () => {
    const wrapper = mountForm()
    expect(wrapper.find('[aria-label="Move MyAnimeList up"]').attributes('disabled')).toBeDefined()
    await wrapper.find('[aria-label="Move IMDb up"]').trigger('click')
    await flushPromises()

    expect(sourceOrder(wrapper).slice(0, 3)).toEqual(['imdb', 'mal', 'lb'])
    expect(wrapper.props('saveSettings')).toHaveBeenCalledWith({
      ratings_order: 'imdb,mal,lb,rt,rta,mc,tmdb,trakt,mdblist,ebert',
    })
    expect(wrapper.text()).toContain('IMDb, position 1 of 10')
  })

  it('saves the Letterboxd scale and previews it for every type', async () => {
    const fetchPreview = makeFetchPreview()
    const fetchLogoPreview = makeFetchPreview()
    const wrapper = mountForm({}, { fetchPreview, fetchLogoPreview })
    await flushPromises()
    expect(isOn(wrapper, 'letterboxd-ten-point')).toBe(false)
    expect(lastArg(fetchPreview.mock.calls[0]!)).toBe(false)

    await byId(wrapper, 'letterboxd-ten-point').trigger('click')
    await flushPromises()
    expect(wrapper.props('saveSettings')).toHaveBeenCalledExactlyOnceWith({ letterboxd_ten_point: true })

    await openTab(wrapper, 'Logo')
    await flushPromises()
    expect(lastArg(fetchLogoPreview.mock.lastCall!)).toBe(true)
  })

  // --- Per type ---

  it.each<[SettingsTab, string[]]>([
    ['poster', ['poster-position', 'poster-badge-direction', 'poster-badge-style', 'poster-badge-split', 'ratings-limit', 'poster-fit', 'textless']],
    ['logo', ['logo-badge-style', 'logo-ratings-limit']],
    ['backdrop', ['backdrop-position', 'backdrop-badge-direction', 'backdrop-badge-style', 'backdrop-ratings-limit']],
    ['episode', ['episode-position', 'episode-badge-direction', 'episode-badge-style', 'episode-ratings-limit', 'episode-blur']],
  ])('has every %s control', (tab, ids) => {
    const wrapper = mountForm({}, { tab })
    const shared = ['label-style', 'badge-size', 'font-size', 'badge-shape', 'badge-background'].map((f) => `${tab}-${f}`)
    expect([...ids, ...shared].filter((id) => !byId(wrapper, id).exists())).toEqual([])
  })

  it('locks the badge style while the shape is pill', async () => {
    const wrapper = mountForm({ logo_badge_shape: 'p' }, { tab: 'logo' })
    expect(byId(wrapper, 'logo-badge-style-v').attributes('disabled')).toBeDefined()
    expect(wrapper.text()).toContain('Pills always render horizontally.')

    await byId(wrapper, 'logo-badge-shape-r').trigger('click')
    expect(byId(wrapper, 'logo-badge-style-v').attributes('disabled')).toBeUndefined()
  })

  it.each([
    ['tr', ['Space from top', 'Space from right']],
    ['bl', ['Space from bottom', 'Space from left']],
    ['tc', ['Space from top']],
    ['r', ['Space from right']],
  ])('offers the edge insets that apply at position %s', (backdrop_position, labels) => {
    const wrapper = mountForm({ backdrop_position }, { tab: 'backdrop' })
    expect(wrapper.findAll('label').map((l) => l.text()).filter((t) => t.startsWith('Space'))).toEqual(labels)
  })

  it('editing a backdrop edge inset auto-saves the new value', async () => {
    const wrapper = mountForm({}, { tab: 'backdrop' })
    await byId(wrapper, 'backdrop-edge-inset-y').setValue(15)
    await flushPromises()

    expect(wrapper.props('saveSettings')).toHaveBeenCalledWith({ backdrop_edge_inset_y: 15 })
  })

  it('makes input ids unique with uid', () => {
    const wrapper = mountForm({}, { tab: 'poster', uid: 'self' })
    expect(wrapper.find('input#ratings-limit-self').exists()).toBe(true)
    expect(wrapper.find('label[for="ratings-limit-self"]').exists()).toBe(true)
  })

  it('fills fields an older server does not send', async () => {
    const {
      poster_font_size: _p,
      logo_font_size: _l,
      backdrop_font_size: _b,
      episode_font_size: _e,
      ...legacy
    } = defaultSettings
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({}, { settings: legacy as RenderSettings, fetchPreview, tab: 'poster' })
    await flushPromises()
    expect(fontSizeArg(fetchPreview.mock.calls[0]!)).toBe('m')

    await byId(wrapper, 'textless').trigger('click')
    await flushPromises()
    expect(wrapper.props('saveSettings')).toHaveBeenCalledExactlyOnceWith({ textless: true })
  })

  // --- Saving ---

  it('saves only what was edited', async () => {
    const wrapper = mountForm({}, { tab: 'poster' })
    await flushPromises()
    expect(wrapper.props('saveSettings')).not.toHaveBeenCalled()

    await byId(wrapper, 'poster-font-size-l').trigger('click')
    await flushPromises()

    expect(wrapper.props('saveSettings')).toHaveBeenCalledExactlyOnceWith({ poster_font_size: 'l' })
    expect(status(wrapper).text()).toBe('Saved')
  })

  it('sends edits made during a save together in one more, and keeps them on screen', async () => {
    const first = deferred<void>()
    let stored: RenderSettings = { ...defaultSettings }
    const saveSettings: Mock<Props['saveSettings']> = vi.fn(async (changes) => {
      if (saveSettings.mock.calls.length === 1) await first.promise
      stored = { ...stored, ...changes }
      return stored
    })
    const wrapper = mountForm({}, { tab: 'poster', saveSettings })

    await byId(wrapper, 'textless').trigger('click')
    expect(status(wrapper).attributes('data-status')).toBe('saving')
    await byId(wrapper, 'poster-font-size-l').trigger('click')
    // A tab switch must not lose them either.
    await openTab(wrapper, 'Logo')
    await byId(wrapper, 'logo-badge-size-xl').trigger('click')
    expect(saveSettings).toHaveBeenCalledTimes(1)

    first.resolve()
    await flushPromises()
    expect(saveSettings).toHaveBeenCalledTimes(2)
    expect(saveSettings).toHaveBeenLastCalledWith({ poster_font_size: 'l', logo_badge_size: 'xl' })
    expect(isOn(wrapper, 'logo-badge-size-xl')).toBe(true)
    expect(stored.textless).toBe(true)
    expect(status(wrapper).attributes('data-status')).toBe('saved')
  })

  it('goes back to the saved value and says why when a save fails', async () => {
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({}, {
      tab: 'poster',
      fetchPreview,
      saveSettings: vi.fn().mockResolvedValue('Invalid font size'),
    })
    await flushPromises()

    await byId(wrapper, 'poster-font-size-l').trigger('click')
    await flushPromises()
    expect(status(wrapper).text()).toBe('Invalid font size')
    expect(isOn(wrapper, 'poster-font-size-m')).toBe(true)
    expect(wrapper.props('saveSettings')).toHaveBeenCalledTimes(1)
  })

  it('says so when the save request itself fails', async () => {
    const wrapper = mountForm({}, { saveSettings: vi.fn().mockRejectedValue(new Error('offline')) })
    await byId(wrapper, 'fanart').trigger('click')
    await flushPromises()
    expect(status(wrapper).text()).toBe('Failed to save')
    expect(isOn(wrapper, 'fanart')).toBe(false)
  })

  it('takes over refreshed settings without saving them back', async () => {
    const wrapper = mountForm()
    await wrapper.setProps({ settings: { ...defaultSettings, image_source: 'f' } })
    await flushPromises()
    expect(isOn(wrapper, 'fanart')).toBe(true)
    expect(wrapper.props('saveSettings')).not.toHaveBeenCalled()
  })

  it('reset shows the defaults and refreshes the preview without saving', async () => {
    const fetchPreview = makeFetchPreview()
    const wrapper = mountForm({ ratings_limit: 7, is_default: false }, {
      tab: 'poster',
      fetchPreview,
      resetSettings: vi.fn().mockResolvedValue(true),
      loadSettings: vi.fn().mockResolvedValue({ ...defaultSettings, is_default: true }),
    })
    await flushPromises()
    expect(wrapper.vm.isDefault).toBe(false)

    await wrapper.vm.reset()
    vi.advanceTimersByTime(500)
    await flushPromises()

    expect(wrapper.vm.isDefault).toBe(true)
    expect((byId(wrapper, 'ratings-limit').element as HTMLInputElement).value).toBe('3')
    expect(fetchPreview.mock.lastCall![0]).toBe(3)
    expect(wrapper.props('saveSettings')).not.toHaveBeenCalled()
  })

  it('a failed reset keeps the settings', async () => {
    const wrapper = mountForm({ ratings_limit: 7 }, { tab: 'poster', resetSettings: vi.fn().mockResolvedValue(false) })
    await wrapper.vm.reset()
    await flushPromises()
    expect(status(wrapper).text()).toBe('Failed to reset')
    expect((byId(wrapper, 'ratings-limit').element as HTMLInputElement).value).toBe('7')
  })
})
