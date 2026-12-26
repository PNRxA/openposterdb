import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { SettingPairs, SettingUsage } from '@/lib/api'
import SettingsStatsView from '@/views/SettingsStatsView.vue'

const mockAdminApi = vi.hoisted(() => ({ getUsageStats: vi.fn(), getSettingPairs: vi.fn() }))
vi.mock('@/lib/api', () => ({ adminApi: mockAdminApi }))

const DAY = 86400
const TODAY = Date.UTC(2026, 11, 24) / 1000
const ok = (body: unknown) => ({ ok: true, json: () => Promise.resolve(body) })

const setting = (from_url: number, from_api_key: number, from_defaults: number, values: [string, number][]): SettingUsage => ({
  requests: from_url + from_api_key + from_defaults,
  from_url,
  url_changed: Math.floor(from_url / 2),
  from_api_key,
  from_defaults,
  values: values.map(([value, requests]) => ({ value, requests })),
})
const SETTINGS = {
  badge_shape: setting(0, 0, 200, [['r', 200]]),
  blur: setting(0, 0, 0, []),
  font_size: setting(0, 0, 200, [['m', 200]]),
  brand_new: setting(1, 0, 199, [['x', 200]]),
  lang: setting(50, 20, 30, [['en', 60], ['other', 40]]),
  ratings_exclude: setting(120, 0, 80, [['rt', 110], ['rta', 100], ['', 80], ['mc', 70], ['lb', 60], ['mal', 50]]),
}
const usage = (settings_since = TODAY - 90 * DAY) => ({
  bucket_secs: DAY,
  buckets: Array.from({ length: 7 }, (_, i) => ({ start: TODAY - (6 - i) * DAY })),
  settings: SETTINGS,
  settings_since,
})

const PILL = { setting: 'badge_shape', value: 'p' }
const GERMAN = { setting: 'lang', value: 'de' }
const IMDB = { setting: 'ratings_order', value: 'imdb' }
const pairs = (changes: Partial<SettingPairs> = {}): SettingPairs => ({
  range: '7d',
  requests: 1000,
  requests_with_choice: 500,
  settings: [
    { setting: 'badge_shape', requests: 400 },
    { setting: 'lang', requests: 300 },
    { setting: 'ratings_order', requests: 100 },
  ],
  setting_pairs: [
    { a: { setting: 'badge_shape' }, b: { setting: 'lang' }, requests: 100, a_requests: 200, b_requests: 300, expected: 80 },
    { a: { setting: 'lang' }, b: { setting: 'ratings_order' }, requests: 299, a_requests: 300, b_requests: 100_000, expected: 20 },
  ],
  values: [{ ...PILL, requests: 400 }, { ...GERMAN, requests: 200 }, { ...IMDB, requests: 100 }],
  value_pairs: [
    { a: PILL, b: GERMAN, requests: 100, a_requests: 400, b_requests: 200, expected: 80 },
    { a: GERMAN, b: IMDB, requests: 60, a_requests: 120, b_requests: 100, expected: 20 },
    // Too few to call it a link.
    { a: PILL, b: IMDB, requests: 5, a_requests: 400, b_requests: 100, expected: 0.1 },
  ],
  defaults: {
    badge_shape: [{ value: 'r', images: ['poster', 'logo', 'backdrop', 'episode'] }],
    lang: [{ value: 'en', images: ['poster'] }, { value: 'de', images: ['logo'] }],
    ratings_exclude: ['rt', 'mc'].map((value) => ({ value, images: ['poster', 'logo', 'backdrop', 'episode'] })),
  },
  ...changes,
})

let wrapper: VueWrapper
async function mountView(path = '/admin/stats/settings') {
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:path(.*)*', component: SettingsStatsView }] })
  await router.push(path)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  wrapper = mount(SettingsStatsView, {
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

describe('SettingsStatsView', () => {
  beforeEach(() => {
    mockAdminApi.getUsageStats.mockReset().mockResolvedValue(ok(usage()))
    mockAdminApi.getSettingPairs.mockReset().mockResolvedValue(ok(pairs()))
  })
  afterEach(() => wrapper.unmount())

  it('lists the values of each setting and where they came from', async () => {
    await mountView()
    expect(items('Settings set in the URL')).toEqual(['Excluded ratings 60 of 120', 'Language 25 of 50', 'brand_new 0 of 1'])
    expect(items('Language')).toEqual(['English (default for posters) 60 60%', 'Unlisted languages 40 40%'])
    expect(panel('Language').text()).toContain('Posters and logos. Default: English for posters and German for logos. 50% set in the URL, 20% changed by the API key')
    expect(panel('Badge shape').text()).toContain('Default: Rounded. Always the default')
    expect(items('Badge shape')).toEqual(['Rounded (default) 200 100%'])
    expect(panel('Excluded ratings').text()).toContain('Default: Rotten Tomatoes (Critics) and Metacritic.')
    expect(items('brand_new')).toEqual(['x 200 100%'])
    // They don't add up, so the rest isn't summed up.
    expect(items('Excluded ratings')).toHaveLength(4)
  })

  it('reads the matrix by row', async () => {
    await mountView()
    const rows = wrapper.findAll('[data-testid="matrix"] tbody tr')
    const text = rows.map((row) => row.findAll('td').map((td) => td.text()))
    expect(text).toEqual([
      ['Same setting', '50%', 'Not applicable–'],
      ['33%', 'Same setting', '>99%'],
      ['Not applicable–', '<1%', 'Same setting'],
    ])
    expect(rows[0]!.findAll('td')[1]!.attributes('title')).toBe('100 of 200 requests that change Badge shape also change Language')
  })

  it('compares pairs with chance', async () => {
    await mountView()
    expect(items('Most common pairs')[0]).toBe('Badge shape: Pill + Language: German 100 1.3×')
    expect(items('Strongest links')).toEqual(['Language: German + Rating order: IMDb first 3× 60'])
    expect(items('Chosen together with')).toEqual(['Language: German 100 25% · 1.3×', 'Rating order: IMDb first 5 1.3% · 50×'])
  })

  it('shows what goes with the picked choice', async () => {
    await mountView()
    await wrapper.getComponent({ name: 'SelectRoot' }).vm.$emit('update:modelValue', 'ratings_order=imdb')
    await flushPromises()
    expect(items('Chosen together with')).toEqual(['Language: German 60 60% · 3×', 'Badge shape: Pill 5 5% · 50×'])
  })

  it('does not claim what it cannot know', async () => {
    mockAdminApi.getSettingPairs.mockResolvedValue(ok(pairs({ value_pairs: [] })))
    await mountView()
    expect(panel('Chosen together with').text()).toContain('Edge insets are not included.')
    wrapper.unmount()
    const rare = { a: PILL, b: GERMAN, requests: 1, a_requests: 400, b_requests: 200, expected: 80 }
    mockAdminApi.getSettingPairs.mockResolvedValue(ok(pairs({ value_pairs: [rare] })))
    await mountView()
    expect(items('Most common pairs')[0]).toContain('<0.1×')
  })

  it('names the settings that nobody changes', async () => {
    await mountView()
    const unused = wrapper.get('[data-testid="unused"]').text()
    expect(unused).toContain('Font size')
    expect(unused).not.toContain('Language')
    // No request was for an image that it applies to.
    expect(unused).not.toContain('Spoiler blur')
  })

  it('links to the defaults', async () => {
    await mountView()
    expect(wrapper.findAll('a').find((a) => a.text() === "this server's defaults")!.attributes('href')).toBe('/admin/settings')
  })

  it('says how much is known', async () => {
    await mountView()
    expect(wrapper.get('[data-testid="settings-note"]').text()).toContain('50% of 1,000 requests')
    expect(wrapper.text()).not.toContain('Settings are counted since')
    wrapper.unmount()

    mockAdminApi.getUsageStats.mockResolvedValue(ok(usage(TODAY - DAY)))
    mockAdminApi.getSettingPairs.mockResolvedValue(
      ok(pairs({ settings: [], setting_pairs: [], values: [], value_pairs: [], requests_with_choice: 0 })),
    )
    await mountView()
    expect(wrapper.text()).toMatch(/Settings are counted since Wed.*23/)
    expect(wrapper.text()).toContain('Fewer than two settings were changed in this period.')
    wrapper.unmount()

    mockAdminApi.getSettingPairs.mockResolvedValue(ok(pairs({ requests: 0 })))
    await mountView()
    expect(wrapper.text()).toContain('No settings counted in this period.')
  })

  it('has the range in the URL, without the hourly one', async () => {
    const router = await mountView('/admin/stats/settings?range=24h')
    expect(mockAdminApi.getSettingPairs).toHaveBeenCalledExactlyOnceWith('7d')
    expect(wrapper.find('[data-testid="range-24h"]').exists()).toBe(false)
    await wrapper.get('[data-testid="range-30d"]').trigger('click')
    await flushPromises()
    expect(mockAdminApi.getSettingPairs).toHaveBeenLastCalledWith('30d')
    expect(router.currentRoute.value.query).toEqual({ range: '30d' })
    expect(wrapper.findAll('a').find((a) => a.text() === 'All stats')!.attributes('href')).toBe('/admin/stats?range=30d')
  })

  it('recovers from a failure', async () => {
    mockAdminApi.getSettingPairs.mockResolvedValue({ ok: false, status: 500 })
    await mountView()
    const alert = wrapper.get('[role="alert"]')
    expect(alert.text()).toContain('Could not load the settings figures.')
    mockAdminApi.getSettingPairs.mockResolvedValue(ok(pairs()))
    await alert.get('button').trigger('click')
    await flushPromises()
    expect(wrapper.find('[data-testid="settings-stats"]').exists()).toBe(true)
  })
})
