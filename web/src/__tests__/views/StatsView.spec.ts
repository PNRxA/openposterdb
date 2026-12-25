import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { CacheStats, CdnCounts, CdnStats, RequestCounts, UsageRange, UsageStats } from '@/lib/api'
import StatsView from '@/views/StatsView.vue'

const mockAdminApi = vi.hoisted(() => ({ getUsageStats: vi.fn(), getCdnStats: vi.fn(), getCacheStats: vi.fn() }))
vi.mock('@/lib/api', () => ({ adminApi: mockAdminApi }))

const DAY = 86400
const TODAY = Date.UTC(2026, 11, 24) / 1000

const counts = (values: Partial<RequestCounts> = {}): RequestCounts => {
  const all = { hits: 0, renders: 0, redirects: 0, client_errors: 0, server_errors: 0, background_renders: 0, ...values }
  return { ...all, requests: all.hits + all.renders + all.redirects + all.client_errors + all.server_errors }
}

function usage(range: UsageRange = '7d', changes: Partial<UsageStats> = {}): UsageStats {
  const totals = counts({ hits: 900, renders: 100, redirects: 200, client_errors: 30, server_errors: 4, background_renders: 7 })
  return {
    range,
    bucket_secs: DAY,
    tracking_since: TODAY - 90 * DAY,
    totals,
    buckets: Array.from({ length: 7 }, (_, i) => ({ start: TODAY - (6 - i) * DAY, ...(i === 6 ? totals : counts()) })),
    by_kind: { poster: totals, logo: counts(), backdrop: counts(), episode: counts() },
    upstream: [
      { service: 'tmdb', calls: 1000, errors: 50 },
      { service: 'fanart', calls: 10, errors: 0 },
    ],
    api_keys: Array.from({ length: 9 }, (_, i) => ({ id: i, name: i ? `Key ${i}` : 'Free key', requests: 90 - i * 10 })),
    ...changes,
  }
}

function cache(changes: Partial<CacheStats> = {}): CacheStats {
  return {
    generated_at: TODAY + 3600,
    by_kind: { poster: 60, logo: 20, backdrop: 15, episode: 5 },
    daily: [
      { date: '2026-12-23', first_cached: 3, last_rendered: 0 },
      { date: '2026-12-24', first_cached: 1, last_rendered: 5 },
    ],
    breakdowns: {
      id_type: [{ value: 'imdb', count: 100 }],
      image_size: [{ value: 'very-large', count: 60 }, { value: 'small', count: 38 }],
      language: ['en', 'de', 'fr', 'es', 'it', 'ja', 'nl'].map((value, i) => ({ value, count: 40 - i * 5 })),
      badge_style: [{ value: 'h', count: 98 }],
      image_source: [{ value: 't', count: 90 }, { value: 'f', count: 8 }],
    },
    unparsed_images: 2,
    top_titles: [{ id_type: 'imdb', id_value: 'tt0111161', variants: 12 }],
    decades: [{ decade: 1970, titles: 1 }, { decade: 1990, titles: 4 }],
    titles_without_date: 1,
    ratings: { titles: 100, sources: [{ source: 'imdb', titles: 97 }, { source: 'lb', titles: 50 }] },
    api_keys: { active_7d: 1, active_30d: 0, idle: 0, never_used: 2 },
    ...changes,
  }
}

const cdnCounts = (values: Partial<CdnCounts> = {}): CdnCounts => ({ requests: 0, hits: 0, no_cache: 0, bytes: 0, ...values })

/** The newest figures are from noon today. */
function cdn(range: UsageRange = '7d', changes: Partial<CdnStats> = {}): CdnStats {
  const totals = cdnCounts({ requests: 123_456, hits: 98_765, bytes: 12_345_678_900 })
  return {
    configured: true,
    range,
    bucket_secs: DAY,
    fetched_at: TODAY + 12.25 * 3600,
    error: null,
    backfilling: false,
    since: TODAY - 60 * DAY,
    until: TODAY + 12 * 3600,
    missing_hours: 0,
    totals,
    buckets: Array.from({ length: 7 }, (_, i) => ({ start: TODAY - (6 - i) * DAY, ...(i === 6 ? totals : cdnCounts()) })),
    by_kind: { poster: totals, logo: cdnCounts(), backdrop: cdnCounts(), episode: cdnCounts() },
    combined: { since: TODAY - 6 * DAY, cdn_hits: 9000, server_hits: 500, renders: 500 },
    ...changes,
  }
}

const EMPTY_CACHE: Partial<CacheStats> = {
  by_kind: { poster: 0, logo: 0, backdrop: 0, episode: 0 },
  breakdowns: { id_type: [], image_size: [], language: [], badge_style: [], image_source: [] },
  unparsed_images: 0,
  top_titles: [],
  decades: [],
  ratings: { titles: 0, sources: [] },
}

const ok = (body: unknown) => ({ ok: true, json: () => Promise.resolve(body) })
const failed = { ok: false, status: 500 }

let wrapper: VueWrapper
async function mountView(path = '/admin/stats') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:path(.*)*', component: StatsView }],
  })
  await router.push(path)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  wrapper = mount(StatsView, {
    attachTo: document.body,
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return router
}

const panel = (title: string) => {
  const heading = wrapper.findAll('h3').find((h) => h.text() === title)
  return wrapper.get(`[role="group"][aria-labelledby="${heading!.attributes('id')}"]`)
}
const items = (title: string) => panel(title).findAll('li').map((li) => li.findAll('span').map((s) => s.text()).join(' '))
const button = (text: string) => wrapper.findAll('button').filter((b) => b.text() === text)
const figure = (key: string) => wrapper.get(`[data-testid="figure-${key}"]`).text()

describe('StatsView', () => {
  beforeEach(() => {
    mockAdminApi.getUsageStats.mockReset().mockImplementation(async (range: UsageRange) => ok(usage(range)))
    mockAdminApi.getCdnStats.mockReset().mockImplementation(async (range: UsageRange) => ok(cdn(range)))
    mockAdminApi.getCacheStats.mockReset().mockResolvedValue(ok(cache()))
  })
  afterEach(() => wrapper.unmount())

  it('shows skeletons while loading', async () => {
    mockAdminApi.getUsageStats.mockReturnValue(new Promise(() => {}))
    mockAdminApi.getCacheStats.mockReturnValue(new Promise(() => {}))
    await mountView()
    expect(wrapper.findAll('[data-slot="skeleton"]').length).toBeGreaterThan(8)
    expect(wrapper.find('[role="alert"]').exists()).toBe(false)
  })

  describe('usage', () => {
    it('shows the figures of the last 7 days', async () => {
      await mountView()
      expect(mockAdminApi.getUsageStats).toHaveBeenCalledExactlyOnceWith('7d')
      expect(figure('requests')).toBe('1,234200 of them redirects')
      expect(figure('hit-rate')).toContain('90%')
      expect(figure('renders')).toBe('100Plus 7 in the background')
      expect(figure('errors')).toBe('3430 client, 4 server')
    })

    it('has a dash for the hit rate without served images', async () => {
      const totals = counts({ redirects: 5 })
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { totals })))
      await mountView()
      expect(figure('hit-rate')).toContain('—')
    })

    it('says what is counted, and explains redirects only when there are any', async () => {
      await mountView()
      const note = () => wrapper.get('[data-testid="usage-note"]').text()
      expect(note()).toContain('CDN')
      expect(note()).toContain('one view counts as two requests')
      expect(note()).not.toContain('Counts go back')
      wrapper.unmount()

      mockAdminApi.getUsageStats.mockResolvedValue(
        ok(usage('7d', { totals: counts({ hits: 5 }), tracking_since: TODAY - 2 * DAY + 3600 })),
      )
      await mountView()
      expect(note()).not.toContain('two requests')
      expect(note()).toMatch(/Counts go back to Tue.*22/)
    })

    it('explains itself before the first request', async () => {
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { tracking_since: null, totals: counts() })))
      await mountView()
      expect(wrapper.text()).toContain('No requests counted yet.')
      expect(wrapper.text()).toContain('Counting has started')
      expect(wrapper.find('[data-testid="usage"]').exists()).toBe(false)
    })

    it('reports a failed refresh before the first request too', async () => {
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { tracking_since: null, totals: counts() })))
      await mountView()
      expect(wrapper.find('[role="alert"]').exists()).toBe(false)

      mockAdminApi.getUsageStats.mockResolvedValue(failed)
      await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
      await flushPromises()
      expect(wrapper.get('[role="alert"]').text()).toContain('Could not refresh.')
      expect(wrapper.text()).toContain('No requests counted yet.')

      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage()))
      await button('Try again')[0]!.trigger('click')
      await flushPromises()
      expect(wrapper.find('[role="alert"]').exists()).toBe(false)
      expect(figure('requests')).toContain('1,234')
    })

    it('lists upstream calls with errors, and folds quiet API keys', async () => {
      await mountView()
      expect(items('Upstream calls')).toEqual(['TMDB 1,000 50 failed (5%)', 'Fanart.tv 10 None failed'])
      const keys = () => items('Requests by API key')
      expect(keys()).toHaveLength(7)
      expect(keys()[0]).toBe('Free key 90 7.3%')
      expect(keys()[6]).toBe('Other (3) 60 4.9%')
      await button('Show all 9')[0]!.trigger('click')
      expect(keys()).toHaveLength(9)
      expect(keys()[8]).toContain('Key 8 10')
    })

    it('reads a chart with the arrow keys', async () => {
      await mountView()
      const chart = panel('Requests over time')
      const plot = chart.get('[data-testid="plot"]')
      expect(chart.find('[data-testid="chart-tooltip"]').exists()).toBe(false)
      await plot.trigger('keydown', { key: 'End' })
      expect(chart.get('[data-testid="chart-tooltip"]').text()).toMatch(/24.*\(so far\)1,234Total900 ?From cache/)
      expect(chart.get('[aria-live]').text()).toContain('Total 1,234, From cache 900, Rendered 100')
      await plot.trigger('keydown', { key: 'ArrowLeft' })
      expect(chart.get('[data-testid="chart-tooltip"]').text()).toMatch(/23.*0Total/)
      await plot.trigger('keydown', { key: 'Escape' })
      expect(chart.find('[data-testid="chart-tooltip"]').exists()).toBe(false)
    })

    it('has a table for each chart', async () => {
      await mountView()
      const chart = panel('Requests over time')
      await chart.get('button').trigger('click')
      expect(chart.findAll('thead th').map((th) => th.text())).toEqual([
        'Day', 'Total', 'From cache', 'Rendered', 'Redirects', 'Client errors', 'Server errors',
      ])
      expect(chart.findAll('tbody tr')).toHaveLength(7)
      expect(chart.findAll('tbody tr')[6]!.findAll('td').map((td) => td.text())).toEqual(['1,234', '900', '100', '200', '30', '4'])
      await chart.get('button').trigger('click')
      expect(chart.find('table').exists()).toBe(false)
    })

    it('keeps the figures up while another range loads', async () => {
      const router = await mountView()
      let respond = (_: unknown) => {}
      mockAdminApi.getUsageStats.mockReturnValue(new Promise((resolve) => (respond = resolve)))
      await wrapper.get('[data-testid="range-30d"]').trigger('click')
      await flushPromises()
      expect(mockAdminApi.getUsageStats).toHaveBeenLastCalledWith('30d')
      expect(router.currentRoute.value.query).toEqual({ range: '30d' })
      expect(figure('requests')).toContain('1,234')
      expect(wrapper.get('[data-testid="usage"]').attributes('aria-busy')).toBe('true')

      respond(ok(usage('30d', { totals: counts({ hits: 5678 }) })))
      await flushPromises()
      expect(figure('requests')).toContain('5,678')
      expect(wrapper.get('[data-testid="usage"]').attributes('aria-busy')).toBe('false')
    })

    it('takes a known range from the URL', async () => {
      await mountView('/admin/stats?range=90d')
      expect(mockAdminApi.getUsageStats).toHaveBeenCalledWith('90d')
      wrapper.unmount()
      await mountView('/admin/stats?range=1y')
      expect(mockAdminApi.getUsageStats).toHaveBeenLastCalledWith('7d')
    })
  })

  describe('asking for the usage again', () => {
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
    })
    afterEach(() => {
      vi.useRealTimers()
    })
    const focus = async () => {
      window.dispatchEvent(new Event('visibilitychange'))
      await flushPromises()
    }
    const choose = async (range: UsageRange) => {
      await wrapper.get(`[data-testid="range-${range}"]`).trigger('click')
      await flushPromises()
    }
    const refresh = async () => {
      await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
      await flushPromises()
    }
    const asked = () => mockAdminApi.getUsageStats.mock.calls.map(([range]) => range)

    it('happens on focus only after a minute', async () => {
      await mountView()
      vi.advanceTimersByTime(59_000)
      await focus()
      expect(asked()).toEqual(['7d'])
      vi.advanceTimersByTime(2_000)
      await focus()
      expect(asked()).toEqual(['7d', '7d'])
    })

    it('happens at once on Refresh', async () => {
      await mountView()
      await refresh()
      expect(asked()).toEqual(['7d', '7d'])
    })

    it('happens at once on Try again', async () => {
      await mountView()
      mockAdminApi.getUsageStats.mockResolvedValueOnce(failed)
      await refresh()
      await button('Try again')[0]!.trigger('click')
      await flushPromises()
      expect(asked()).toEqual(['7d', '7d', '7d'])
      expect(wrapper.find('[role="alert"]').exists()).toBe(false)
    })

    it('is not needed for a range seen within a minute', async () => {
      await mountView()
      await choose('30d')
      await choose('7d')
      expect(asked()).toEqual(['7d', '30d'])
      vi.advanceTimersByTime(61_000)
      await choose('30d')
      expect(asked()).toEqual(['7d', '30d', '30d'])
    })

    it('is needed for the other ranges after Refresh', async () => {
      await mountView()
      await choose('30d')
      await refresh()
      expect(asked()).toEqual(['7d', '30d', '30d'])
      await choose('7d')
      expect(asked()).toEqual(['7d', '30d', '30d', '7d'])
    })

    it('happens every 30 seconds until the first request is counted', async () => {
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { tracking_since: null, totals: counts() })))
      await mountView()
      vi.advanceTimersByTime(30_000)
      await flushPromises()
      expect(asked()).toHaveLength(2)

      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage()))
      vi.advanceTimersByTime(30_000)
      await flushPromises()
      expect(figure('requests')).toContain('1,234')
      vi.advanceTimersByTime(300_000)
      await flushPromises()
      expect(asked()).toHaveLength(3)
    })
  })

  describe('cache', () => {
    it('shows the images by kind and setting', async () => {
      await mountView()
      expect(figure('poster')).toBe('6060% of images')
      expect(wrapper.get('[data-testid="generated-at"]').text()).toContain('every 5 minutes')
      expect(items('Images by ID type')).toEqual(['IMDb 100 100%'])
      expect(items('Images by size')).toEqual(['Small 38 38.8%', 'Very large 60 61.2%'])
      expect(items('Images by badge style')).toEqual(['Horizontal 98 100%'])
      expect(items('Images by artwork source')).toEqual(['TMDB 90 91.8%', 'Fanart.tv 8 8.2%'])
      expect(items('Images by language')).toHaveLength(6)
      expect(items('Images by language')[5]).toMatch(/^Other \(2\) 25 /)
      expect(items('Titles with most variants')).toEqual(['imdb/tt0111161 12'])
      expect(items('Ratings available')).toEqual(['IMDb 97% 97', 'Letterboxd 50% 50'])
      expect(items('API keys by last use')).toHaveLength(4)
      expect(wrapper.get('[data-testid="unparsed"]').text()).toContain('2 images from older versions')
    })

    it('labels the days as images that are still cached, on UTC days', async () => {
      await mountView()
      const chart = panel('Last rendered')
      expect(chart.text()).toContain('Images still in the cache, by UTC day. Not a count of all renders.')
      await chart.get('button').trigger('click')
      const rows = chart.findAll('tbody tr').map((tr) => tr.text())
      expect(rows[0]).toMatch(/23.*2026.*0$/)
      expect(rows[1]).toMatch(/24.*2026.*5$/)
    })

    it('fills in decades without titles', async () => {
      await mountView()
      const chart = panel('Titles by release decade')
      expect(chart.text()).toContain('1 more title has no known date')
      await chart.get('button').trigger('click')
      expect(chart.findAll('tbody tr').map((tr) => tr.findAll('th, td').map((c) => c.text()))).toEqual([
        ['1970s', '1'], ['1980s', '0'], ['1990s', '4'],
      ])
    })

    it('handles an empty cache', async () => {
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache(EMPTY_CACHE)))
      await mountView()
      expect(wrapper.findAll('h3').map((h) => h.text())).not.toContain('Titles by release decade')
      expect(wrapper.text()).toContain('No images cached yet.')
      expect(wrapper.text()).toContain('No ratings looked up yet.')
      expect(wrapper.findAll('h3').map((h) => h.text())).not.toContain('Images by language')
      expect(items('API keys by last use')).toHaveLength(4)
    })
  })

  it('keeps showing the titles looked up after the images are cleared', async () => {
    mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ by_kind: { poster: 0, logo: 0, backdrop: 0, episode: 0 } })))
    await mountView()
    expect(wrapper.text()).toContain('No images cached yet.')
    expect(items('Ratings available')).toHaveLength(2)
    expect(panel('Titles by release decade').text()).toContain('Titles looked up so far')
  })

  describe('texts for where images are kept', () => {
    const shown = () => wrapper.text().replace(/\s+/g, ' ')
    const FILES = ['Images served from cache', 'From cache', 'First cached', 'Images still in the cache, by UTC day', 'Cached images per title']
    const MEMORY = [
      'Server memory only, without CDN hits', 'From memory', '90% memory hit rate', 'Images on record',
      'Images this server has made, whether or not the CDN still has them. As of', 'First rendered',
      'Images on record, by UTC day', 'Images on record per title',
    ]

    it.each([[undefined], [false]])('speaks of the cache when external_cache_only is %s', async (external_cache_only) => {
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { external_cache_only })))
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ external_cache_only })))
      await mountView()
      for (const text of FILES) expect(shown()).toContain(text)
      for (const text of MEMORY) expect(shown()).not.toContain(text)
      expect(wrapper.findAll('h2').map((h) => h.text())).toEqual(['Usage', 'Cache'])
      expect(wrapper.get('[data-testid="generated-at"]').text()).toMatch(/^As of /)
      expect(panel('Requests by image type').text()).toContain('90% hit rate')
    })

    it('speaks of memory and records with external_cache_only', async () => {
      mockAdminApi.getUsageStats.mockResolvedValue(ok(usage('7d', { external_cache_only: true })))
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ external_cache_only: true })))
      await mountView()
      for (const text of MEMORY) expect(shown()).toContain(text)
      expect(shown()).not.toMatch(/cached?\b/i)
      expect(wrapper.findAll('h2').map((h) => h.text())).toEqual(['Usage', 'Images on record'])

      const chart = panel('Requests over time')
      await chart.get('[data-testid="plot"]').trigger('keydown', { key: 'End' })
      expect(chart.get('[data-testid="chart-tooltip"]').text()).toContain('From memory')
      expect(chart.get('[aria-live]').text()).toContain('From memory 900')
      await chart.get('button').trigger('click')
      expect(chart.findAll('thead th').map((th) => th.text())).toContain('From memory')
      expect(wrapper.html()).not.toMatch(/From cache|First cached/i)
    })

    it.each([
      [false, 'No images cached yet.', 'once they have been requested', 'No cached image was first made', 'No cached image was rendered'],
      [true, 'No images on record yet.', 'once this server has made them', 'No image on record was first rendered', 'No image on record was rendered'],
    ])('has empty texts to match when external_cache_only is %s', async (external_cache_only, title, text, first, last) => {
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ ...EMPTY_CACHE, external_cache_only })))
      await mountView()
      expect(shown()).toContain(title)
      expect(shown()).toContain(text)
      wrapper.unmount()

      const daily = [{ date: '2026-12-24', first_cached: 0, last_rendered: 0 }]
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ daily, external_cache_only })))
      await mountView()
      expect(shown()).toContain(first)
      expect(shown()).toContain(last)
    })

    it('decides per section', async () => {
      mockAdminApi.getUsageStats.mockResolvedValue(failed)
      mockAdminApi.getCacheStats.mockResolvedValue(ok(cache({ external_cache_only: true })))
      await mountView()
      expect(shown()).toContain('Images on record per title')
    })
  })

  describe('CDN', () => {
    const usageWithCdn = (changes: Partial<UsageStats> = {}) =>
      mockAdminApi.getUsageStats.mockImplementation(async (range: UsageRange) => ok(usage(range, { cdn_stats: true, ...changes })))
    beforeEach(() => {
      usageWithCdn()
    })
    const mountWith = async (changes: Partial<CdnStats>) => {
      mockAdminApi.getCdnStats.mockResolvedValue(ok(cdn('7d', changes)))
      await mountView()
    }
    const section = () => wrapper.get('[aria-labelledby="cdn-heading"]')
    const note = () => wrapper.get('[data-testid="cdn-note"]').text()
    const refresh = async () => {
      await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
      await flushPromises()
    }
    const headings = () => wrapper.findAll('h2').map((h) => h.text())

    it.each([[undefined], [false]])('is left out and not asked for when cdn_stats is %s', async (cdn_stats) => {
      usageWithCdn({ cdn_stats })
      await mountView()
      await refresh()
      expect(mockAdminApi.getCdnStats).not.toHaveBeenCalled()
      expect(headings()).toEqual(['Usage', 'Cache'])
      expect(wrapper.get('[data-testid="usage-note"]').text()).toContain('are not counted.')
      expect(wrapper.text()).not.toContain('see CDN below')
    })

    it('is left out if the server says so itself', async () => {
      mockAdminApi.getCdnStats.mockResolvedValue(ok({ configured: false }))
      await mountView()
      expect(headings()).toEqual(['Usage', 'Cache'])
    })

    it('shows the figures between usage and cache', async () => {
      await mountView()
      expect(mockAdminApi.getCdnStats).toHaveBeenCalledExactlyOnceWith('7d')
      expect(headings()).toEqual(['Usage', 'CDN', 'Cache'])
      expect(figure('cdn-requests')).toBe('≈ 123,456≈ 24,691 sent on to the server')
      expect(figure('cdn-hit-rate')).toContain('80%')
      expect(figure('cdn-bandwidth')).toContain('≈ 12.3 GB')
      expect(figure('cdn-combined')).toBe('95%CDN and server together')
      expect(note()).toContain('Approximate, because Cloudflare samples its data')
      expect(note()).toMatch(/Last fetched: .+, with requests up to .+\./)
      expect(note()).not.toMatch(/go back|missing|itself/)
      expect(wrapper.find('[role="alert"]').exists()).toBe(false)
    })

    it.each([[false, 'Server cache only, see CDN below'], [true, 'Server memory only, see CDN below']])(
      'is pointed to by the usage figures when external_cache_only is %s',
      async (external_cache_only, detail) => {
        usageWithCdn({ external_cache_only })
        await mountView()
        expect(figure('hit-rate')).toContain(detail)
        expect(wrapper.get('[data-testid="usage-note"]').text()).toContain('are not counted here: see CDN below.')
      },
    )

    it('follows the range, and is refreshed with the rest', async () => {
      await mountView()
      await wrapper.get('[data-testid="range-30d"]').trigger('click')
      await flushPromises()
      expect(mockAdminApi.getCdnStats).toHaveBeenLastCalledWith('30d')
      await refresh()
      expect(mockAdminApi.getCdnStats.mock.calls).toEqual([['7d'], ['30d'], ['30d']])
    })

    it('stays when the usage of another range fails to load', async () => {
      await mountView()
      mockAdminApi.getUsageStats.mockResolvedValue(failed)
      await wrapper.get('[data-testid="range-30d"]').trigger('click')
      await flushPromises()
      expect(wrapper.get('[role="alert"]').text()).toContain('usage figures')
      expect(figure('cdn-requests')).toContain('123,456')
    })

    it('has charts of requests, with units for bandwidth', async () => {
      await mountView()
      const requests = panel('Requests at the CDN over time')
      expect(requests.findAll('[aria-label="Legend"] li').map((li) => li.text())).toEqual(['From the CDN', 'Sent on to the server'])
      expect(panel('Requests at the CDN by image type').text()).toContain('80% hit rate')

      const bandwidth = panel('Bandwidth over time')
      await bandwidth.get('[data-testid="plot"]').trigger('keydown', { key: 'End' })
      expect(bandwidth.get('[data-testid="chart-tooltip"]').text()).toMatch(/\(so far\)12.3 GB ?Bandwidth/)
      expect(bandwidth.get('[aria-live]').text()).toContain('Bandwidth 12.3 GB')
      expect(bandwidth.text()).toContain('15 GB')
      await bandwidth.get('button').trigger('click')
      expect(bandwidth.findAll('tbody tr')[6]!.findAll('td').map((td) => td.text())).toEqual(['12.3 GB'])
      expect(items('Bandwidth by image type')).toEqual(['Posters 12.3 GB 100%', 'Logos 0 B 0%', 'Backdrops 0 B 0%', 'Episodes 0 B 0%'])
    })

    it('has a series for what Cloudflare answers itself only when there is any', async () => {
      const totals = cdnCounts({ requests: 1000, hits: 450, no_cache: 100, bytes: 5000 })
      const buckets = [{ start: TODAY, ...totals }]
      await mountWith({ totals, buckets, by_kind: { ...cdn().by_kind, poster: totals } })
      const chart = panel('Requests at the CDN over time')
      expect(chart.findAll('[aria-label="Legend"] li')).toHaveLength(3)
      await chart.get('button').trigger('click')
      expect(chart.findAll('thead th').map((th) => th.text())).toEqual([
        'Day', 'Total', 'From the CDN', 'Sent on to the server', 'Answered by Cloudflare itself',
      ])
      expect(chart.findAll('tbody td').map((td) => td.text())).toEqual(['1,000', '450', '450', '100'])
      expect(figure('cdn-hit-rate')).toContain('50%')
      expect(note()).toContain('left out of the hit rates')
    })

    it('does not show hours that are yet to be fetched as empty', async () => {
      const buckets = Array.from({ length: 24 }, (_, i) => ({ start: TODAY - (10 - i) * 3600, ...cdnCounts({ requests: 1 }) }))
      await mountWith({ bucket_secs: 3600, buckets })
      const chart = panel('Requests at the CDN over time')
      await chart.get('button').trigger('click')
      // 10 hours of yesterday, and today's until noon.
      expect(chart.findAll('tbody tr')).toHaveLength(22)
      expect(chart.text()).not.toContain('so far')
    })

    it('says where the figures begin, and what is missing', async () => {
      await mountWith({
        since: TODAY - 3 * DAY,
        missing_hours: 3,
        combined: { since: TODAY - DAY, cdn_hits: 1, server_hits: 0, renders: 1 },
      })
      expect(note()).toContain('Figures go back to Mon, Dec 21, 2026.')
      expect(note()).toContain('3 hours are missing from this period and count as 0 in the charts.')
      expect(figure('cdn-combined')).toBe('50%CDN and server together, since Wed, Dec 23, 2026')
      wrapper.unmount()
      await mountWith({ missing_hours: 1 })
      expect(note()).toContain('1 hour is missing from this period and counts as 0 in the charts.')
    })

    it('has a dash and a reason without a combined hit rate', async () => {
      await mountWith({ combined: null })
      expect(figure('cdn-combined')).toBe('—No hours yet that both the CDN and the server have counted')
    })

    it.each([
      [{ since: null }, 'No requests at the CDN yet.', 'ENABLE_CDN_REDIRECTS'],
      [{}, 'No requests at the CDN in this period.', 'Last fetched'],
      [{ until: TODAY - 20 * DAY }, 'No figures for this period yet.', 'The newest ones go up to'],
    ])('explains itself without requests, with %o', async (changes, title, text) => {
      await mountWith({ totals: cdnCounts(), combined: null, ...changes })
      expect(section().text()).toContain(title)
      expect(section().text()).toContain(text)
      expect(section().find('[data-testid="figure-cdn-requests"]').exists()).toBe(false)
      expect(section().find('[role="alert"]').exists()).toBe(false)
    })

    it.each([
      ['unauthorized', 'refused the API token', 'CLOUDFLARE_ANALYTICS_TOKEN'],
      ['no_permission', "may not read this zone's analytics", 'Analytics Read'],
      ['zone_not_found', 'could not find the zone', 'Check CLOUDFLARE_ZONE_ID'],
      ['unavailable', 'does not offer these figures', 'plan'],
      ['rate_limited', 'limiting requests', 'pass by itself'],
      ['unreachable', 'Could not reach Cloudflare', 'api.cloudflare.com'],
      ['unexpected', 'unexpected answer', "server's log"],
      ['from_a_newer_server', 'unexpected answer', "server's log"],
    ])('explains the error %s with and without figures', async (kind, title, text) => {
      const error = { kind, at: TODAY } as CdnStats['error']
      await mountWith({ error })
      const alert = () => section().get('[role="alert"]').text()
      for (const part of [title, text, 'figures below may be out of date', 'Images are not affected.']) expect(alert()).toContain(part)
      expect(figure('cdn-requests')).toContain('123,456')
      wrapper.unmount()

      await mountWith({ error, fetched_at: null, since: null, until: null, combined: null, totals: cdnCounts() })
      for (const part of [title, text, 'no figures until it succeeds', 'Images are not affected.']) expect(alert()).toContain(part)
      expect(section().text()).not.toContain('being fetched')
      expect(section().text()).not.toContain('No requests at the CDN')
      expect(section().find('dl').exists()).toBe(false)
    })

    it('shows a skeleton, then reports a failure and recovers', async () => {
      let respond = (_: unknown) => {}
      mockAdminApi.getCdnStats.mockReturnValue(new Promise((resolve) => (respond = resolve)))
      await mountView()
      expect(section().findAll('[data-slot="skeleton"]').length).toBeGreaterThan(4)
      respond(failed)
      await flushPromises()
      expect(section().get('[role="alert"]').text()).toContain('Could not load the CDN figures.')
      expect(figure('requests')).toContain('1,234')

      mockAdminApi.getCdnStats.mockResolvedValue(ok(cdn()))
      await button('Try again')[0]!.trigger('click')
      await flushPromises()
      expect(figure('cdn-requests')).toContain('123,456')

      mockAdminApi.getCdnStats.mockResolvedValue(failed)
      await refresh()
      expect(section().get('[role="alert"]').text()).toContain('Could not refresh.')
      expect(figure('cdn-requests')).toContain('123,456')
    })

    describe('asking again by itself', () => {
      const none = { fetched_at: null, since: null, until: null, combined: null, totals: cdnCounts() }
      const error: CdnStats['error'] = { kind: 'unreachable', at: TODAY }
      beforeEach(() => vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] }))
      afterEach(() => vi.useRealTimers())

      it.each([
        ['until the first figures are in', 30, none, 'The first figures are being fetched.'],
        ['while older figures are fetched', 30, { backfilling: true }, 'Older figures are still being fetched.'],
        ['after an error without figures', 60, { ...none, error }, 'There are no figures until it succeeds.'],
      ])('happens %s, every %i seconds', async (_, seconds, changes, text) => {
        await mountWith(changes)
        expect(section().text()).toContain(text)
        vi.advanceTimersByTime(seconds * 1000 - 1)
        expect(mockAdminApi.getCdnStats).toHaveBeenCalledTimes(1)
        mockAdminApi.getCdnStats.mockResolvedValue(ok(cdn()))
        vi.advanceTimersByTime(1)
        await flushPromises()
        expect(figure('cdn-requests')).toContain('123,456')
        expect(section().text()).not.toContain(text)
        vi.advanceTimersByTime(300_000)
        await flushPromises()
        expect(mockAdminApi.getCdnStats).toHaveBeenCalledTimes(2)
      })

      it('does not happen after an error with figures', async () => {
        await mountWith({ error })
        vi.advanceTimersByTime(300_000)
        await flushPromises()
        expect(mockAdminApi.getCdnStats).toHaveBeenCalledTimes(1)
      })
    })
  })

  it('fails and retries each section on its own', async () => {
    mockAdminApi.getUsageStats.mockResolvedValue(failed)
    await mountView()
    expect(wrapper.findAll('[role="alert"]').map((a) => a.text())).toEqual([expect.stringContaining('usage figures')])
    expect(figure('poster')).toContain('60')

    mockAdminApi.getUsageStats.mockResolvedValue(ok(usage()))
    await button('Try again')[0]!.trigger('click')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').exists()).toBe(false)
    expect(figure('requests')).toContain('1,234')
    expect(mockAdminApi.getCacheStats).toHaveBeenCalledTimes(1)
  })

  it('refreshes both, and keeps the figures if that fails', async () => {
    await mountView()
    mockAdminApi.getCacheStats.mockResolvedValue(failed)
    await wrapper.findAll('button').find((b) => b.text().includes('Refresh'))!.trigger('click')
    await flushPromises()
    expect(mockAdminApi.getUsageStats).toHaveBeenCalledTimes(2)
    expect(mockAdminApi.getCacheStats).toHaveBeenCalledTimes(2)
    expect(wrapper.get('[role="alert"]').text()).toContain('may be out of date')
    expect(figure('poster')).toContain('60')
  })
})
