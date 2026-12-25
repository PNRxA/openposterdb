import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import UrlBuilder from '@/components/landing/UrlBuilder.vue'
import { DEFAULT_RATINGS_ORDER } from '@/lib/constants'
import type { FreeKeyDefaults } from '@/lib/auth-api'
import { useAuthStore } from '@/stores/auth'

const DEFAULTS = {
  lang: 'en', image_source: 't', ratings_order: DEFAULT_RATINGS_ORDER, ratings_exclude: '',
  poster_position: 'bl', poster_label_style: 'i', poster_badge_size: 's', poster_badge_direction: 'h', ratings_limit: 4,
  backdrop_ratings_limit: 6, logo_ratings_limit: 2,
} as unknown as FreeKeyDefaults

const host = window.location.origin
let wrapper: VueWrapper

async function build({ free = false, defaults = null as FreeKeyDefaults | null, reachable = true } = {}) {
  setActivePinia(createPinia())
  const auth = useAuthStore()
  auth.freeApiKeyEnabled = free
  auth.freeKeyDefaults = defaults
  if (reachable) auth.setupRequired = false
  if (!defaults) auth.loadFreeKeyDefaults = vi.fn().mockResolvedValue(undefined)
  wrapper = mount(UrlBuilder)
  await flushPromises()
}
const url = () => wrapper.find('[data-testid="builder-url"]').text()
const params = () => Object.fromEntries(new URL(url()).searchParams)
async function choose(group: string, name: string) {
  const options = wrapper.findAll(`[data-testid="builder-${group}"] [role="radio"]`)
  await options.find((o) => o.text() === name || o.attributes('aria-label') === name)!.trigger('click')
  await flushPromises()
}

describe('UrlBuilder', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, status: 200, blob: () => Promise.resolve(new Blob()) }))
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x')
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})
  })
  afterEach(() => {
    wrapper.unmount()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('spells out every main option for this host', async () => {
    await build({ free: true })
    expect(url()).toBe(
      `${host}/t0-free-rpdb/imdb/poster-default/tt0010323.jpg?position=bc&label_style=o&badge_size=m&badge_direction=d&ratings_limit=3`,
    )
  })

  it("starts from the server's own settings", async () => {
    await build({ free: true, defaults: DEFAULTS })
    expect(params()).toEqual({ position: 'bl', label_style: 'i', badge_size: 's', badge_direction: 'h', ratings_limit: '4' })
  })

  it('updates the URL as options change', async () => {
    await build({ free: true })
    await choose('label-style', 'Text')
    await choose('badge-size', 'Extra large')
    await choose('badge-direction', 'Vertical')
    expect(params()).toMatchObject({ label_style: 't', badge_size: 'xl', badge_direction: 'v' })
  })

  it('leaves out what a logo has no use for', async () => {
    await build({ free: true })
    await choose('image-type', 'Logo')
    expect(url()).toContain('/logo-default/tt0010323.png')
    expect(params()).toEqual({ label_style: 'o', badge_size: 'm', ratings_limit: '5' })
    expect(wrapper.find('[data-testid="builder-position"]').exists()).toBe(false)
  })

  it('keeps an ID that fits, but never replaces one that was typed', async () => {
    await build({ free: true })
    await choose('id-type', 'TMDB')
    expect(url()).toContain('/tmdb/poster-default/movie-234.jpg')
    await choose('image-type', 'Episode')
    expect(url()).toContain('/tmdb/episode-default/episode-1396-S1E1.jpg')
    await wrapper.find('#builder-id-value').setValue('movie-278')
    await choose('image-type', 'Poster')
    expect(url()).toContain('/movie-278.jpg')
  })

  it('stops at an ID that cannot work', async () => {
    await build({ free: true })
    await wrapper.find('#builder-id-value').setValue('nope')
    await flushPromises()
    expect(wrapper.find('#builder-id-problem').text()).toContain('IMDb IDs look like')
    expect(wrapper.find('#builder-id-value').attributes('aria-invalid')).toBe('true')
    for (const b of wrapper.findAll('button').filter((x) => x.text() === 'Copy URL')) {
      expect(b.attributes('disabled')).toBeDefined()
    }
  })

  it('previews exactly the URL shown when the free key is on', async () => {
    await build({ free: true })
    expect(vi.mocked(fetch).mock.calls.map((c) => c[0])).toContain(url())
    expect(wrapper.find('[data-testid="example-note"]').exists()).toBe(false)
  })

  it("waits for the server's settings, so each image is requested once", async () => {
    setActivePinia(createPinia())
    const auth = useAuthStore()
    auth.freeApiKeyEnabled = true
    let answer!: () => void
    auth.loadFreeKeyDefaults = () => new Promise<void>((resolve) => {
      answer = () => { auth.freeKeyDefaults = DEFAULTS; resolve() }
    })
    wrapper = mount(UrlBuilder)
    await flushPromises()
    expect(fetch).not.toHaveBeenCalled()
    expect(wrapper.get('[data-testid="preview"]').text()).toContain('Loading')
    answer()
    await flushPromises()
    const requested = vi.mocked(fetch).mock.calls.map((c) => c[0])
    expect(requested).toContain(url())
    expect(requested.filter((r) => String(r).includes('/poster-default/'))).toEqual([url()])
  })

  it('says what the free key is, only when it is on', async () => {
    await build({ free: true })
    expect(wrapper.text()).toContain("Uses this server's free API key, t0-free-rpdb: read-only")
    expect(wrapper.text()).not.toContain('Replace {api_key}')
    wrapper.unmount()
    await build()
    expect(wrapper.text()).not.toContain('t0-free-rpdb')
    expect(wrapper.text()).not.toContain('Uses this server')
  })

  it('uses a labelled example and asks for a key when the free key is off', async () => {
    await build()
    expect(fetch).not.toHaveBeenCalled()
    expect(url()).toContain('/{api_key}/imdb/')
    expect(wrapper.text()).toContain('Replace {api_key} with your API key.')
    const note = () => wrapper.find('[data-testid="example-note"]').text()
    expect(note()).toContain('made with these options')
    expect(note()).toContain('free API key is off')
    await choose('badge-size', 'Large')
    expect(note()).toContain('showing only badge size large')
  })

  it("says when the server can't be reached", async () => {
    await build({ reachable: false })
    expect(wrapper.find('[data-testid="example-note"]').text()).toContain("server can't be reached")
  })

  it('offers the same title as the other image types', async () => {
    await build({ free: true, defaults: DEFAULTS })
    const backdrop = wrapper.find('[data-testid="companion-backdrop"] code').text()
    expect(backdrop).toBe('/imdb/backdrop-default/tt0010323.jpg?label_style=i&ratings_limit=6')
    await choose('image-type', 'Backdrop')
    expect(wrapper.find('[data-testid="companion-backdrop"]').exists()).toBe(false)
    expect(wrapper.find('[data-testid="companion-poster"]').exists()).toBe(true)
  })

  it('names every badge background differently, also when the server uses the usual one', async () => {
    await build({ free: true, defaults: { ...DEFAULTS, poster_badge_background: 'd' } })
    await wrapper.findAll('button').find((b) => b.text() === 'More options')!.trigger('click')
    await flushPromises()
    const field = wrapper.getComponent({ name: 'ImageOptionFields' }).props('opts').fields
      .find((f: { key: string }) => f.key === 'badge_background')
    const labels = [field.defaultLabel, ...field.options.map((o: { label: string }) => o.label)]
    expect(labels).toEqual(['Default (Source colors)', 'Source colors', 'Dark', 'Transparent', 'None', 'Shared bar'])
    expect(wrapper.get('#free-badge-background').text()).toBe('Default (Source colors)')
  })
})
