import { test, expect, type Page } from '@playwright/test'

const zero = { requests: 0, hits: 0, renders: 0, redirects: 0, client_errors: 0, server_errors: 0, background_renders: 0 }

const setting = (from_url: number, from_defaults: number, values: [string, number][]) => ({
  requests: from_url + from_defaults,
  from_url,
  url_changed: from_url,
  from_api_key: 0,
  from_defaults,
  values: values.map(([value, requests]) => ({ value, requests })),
})

/** Made-up usage, as the test server may not have counted anything yet. */
async function mockUsage(page: Page, mode: { external_cache_only?: boolean } = {}) {
  const today = Math.floor(Date.UTC(2026, 11, 24) / 1000)
  await page.route('**/api/admin/stats/usage?*', (route) => {
    const range = new URL(route.request().url()).searchParams.get('range')!
    const days = range === '30d' ? 30 : 7
    const day = { ...zero, requests: 100, hits: 60, renders: 20, redirects: 15, client_errors: 4, server_errors: 1 }
    const totals = Object.fromEntries(Object.entries(day).map(([key, value]) => [key, value * days]))
    return route.fulfill({
      json: {
        ...mode,
        range,
        bucket_secs: 86400,
        tracking_since: today - 365 * 86400,
        totals,
        buckets: Array.from({ length: days }, (_, i) => ({ start: today - (days - 1 - i) * 86400, ...day })),
        by_kind: { poster: totals, logo: zero, backdrop: zero, episode: zero },
        upstream: [{ service: 'tmdb', calls: 200, errors: 10 }],
        keyed_requests: 50,
        api_keys: [{ id: 0, name: 'Free key', requests: 50 }],
        settings_since: today - 365 * 86400,
        settings: {
          badge_background: setting(20, 30, [['d', 30], ['t', 20]]),
          ratings_order: setting(5, 45, [['mal', 45], ['rta', 5]]),
        },
      },
    })
  })
}

test.describe('stats', () => {
  test.beforeEach(async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)
  })

  test('loads both sections from the server', async ({ page }) => {
    const usage = page.waitForResponse('**/api/admin/stats/usage?range=7d')
    const cache = page.waitForResponse('**/api/admin/stats/cache')
    await page.getByRole('link', { name: 'Stats', exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/stats$/)
    expect((await usage).ok()).toBe(true)
    expect((await cache).ok()).toBe(true)
    await expect(page.getByRole('heading', { name: 'Stats', level: 1 })).toBeVisible()
    // Either there are figures, or the page says why there are none.
    await expect(page.getByTestId('usage').or(page.getByText('No requests counted yet.'))).toBeVisible()
    await expect(page.getByTestId('generated-at')).toBeVisible()
    await expect(page.getByRole('alert')).toHaveCount(0)
  })

  test('changes the range and keeps it on reload', async ({ page }) => {
    await mockUsage(page)
    await page.goto('/admin/stats')
    const requests = page.getByTestId('figure-requests')
    await expect(requests).toContainText('700')
    await expect(page.getByTestId('figure-hit-rate')).toContainText('75%')

    await page.getByRole('radio', { name: 'Last 30 days' }).click()
    await expect(requests).toContainText('3,000')
    await expect(page).toHaveURL(/\?range=30d$/)
    await page.reload()
    await expect(requests).toContainText('3,000')
  })

  test('charts can be read with the pointer, the keyboard and as a table', async ({ page }) => {
    await mockUsage(page)
    await page.goto('/admin/stats')
    const chart = page.getByRole('group', { name: 'Requests over time' }).first()
    const tooltip = chart.getByTestId('chart-tooltip')

    await chart.getByTestId('columns').hover()
    await expect(tooltip).toContainText('Dec 21')
    await expect(tooltip).toContainText('100')
    await page.mouse.move(0, 0)
    await expect(tooltip).toBeHidden()

    await chart.getByTestId('plot').press('End')
    await expect(tooltip).toContainText('Dec 24')
    await page.keyboard.press('ArrowLeft')
    await expect(tooltip).toContainText('Dec 23')

    await chart.getByRole('button', { name: 'Show requests over time as a table' }).click()
    await expect(chart.getByRole('row')).toHaveCount(8)
  })

  for (const width of [375, 1280]) {
    test(`shows which settings are used together on a ${width}px screen`, async ({ page }) => {
      await mockUsage(page)
      const shape = { setting: 'badge_shape', value: 'p' }
      const background = { setting: 'badge_background', value: 't' }
      const names = ['badge_shape', 'badge_background', 'lang', 'position', 'fit', 'split', 'textless', 'badge_size', 'font_size', 'blur']
      await page.route('**/api/admin/stats/settings?*', (route) =>
        route.fulfill({
          json: {
            range: '7d',
            requests: 500,
            requests_with_choice: 300,
            defaults: { badge_background: [{ value: 'd', images: ['poster', 'logo', 'backdrop', 'episode'] }] },
            settings: names.map((setting) => ({ setting, requests: 100 })),
            setting_pairs: [{ a: { setting: 'badge_background' }, b: { setting: 'badge_shape' }, requests: 80, a_requests: 100, b_requests: 100, expected: 20 }],
            values: [{ ...shape, requests: 100 }, { ...background, requests: 100 }],
            value_pairs: [{ a: background, b: shape, requests: 80, a_requests: 100, b_requests: 100, expected: 20 }],
          },
        }),
      )
      await page.setViewportSize({ width, height: 800 })
      await page.goto('/admin/stats')
      await expect(page.getByTestId('settings-in-url').getByRole('listitem').first()).toContainText('Badge background')
      await page.getByRole('link', { name: 'Show more: all settings' }).click()
      await expect(page).toHaveURL(/\/admin\/stats\/settings$/)
      await expect(page.getByRole('table').getByRole('cell', { name: '80%' })).toHaveCount(2)
      await expect(page.getByRole('group', { name: 'Strongest links' })).toContainText('4×')

      await expect(page.getByRole('group', { name: 'Badge background' })).toContainText('Default: ')

      const partners = page.getByRole('group', { name: 'Chosen together with' })
      await expect(partners.getByRole('listitem')).toContainText('Badge background: Transparent')
      await partners.getByRole('combobox').click()
      await page.getByRole('option', { name: 'Badge background: Transparent' }).click()
      await expect(partners.getByRole('listitem')).toContainText('Badge shape: Pill')
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
    })
  }

  test('one section can fail and recover without the other', async ({ page }) => {
    // The page retries by itself first.
    test.slow()
    await mockUsage(page)
    await page.route('**/api/admin/stats/cache', (route) => route.fulfill({ status: 500 }))
    await page.goto('/admin/stats')
    await expect(page.getByTestId('figure-requests')).toContainText('700')
    const alert = page.getByRole('alert').filter({ hasText: 'Could not load the cache figures.' })
    await expect(alert).toBeVisible({ timeout: 20_000 })

    await page.unroute('**/api/admin/stats/cache')
    await alert.getByRole('button', { name: 'Try again' }).click()
    await expect(page.getByTestId('generated-at')).toBeVisible()
    await expect(alert).toBeHidden()
  })

  for (const width of [375, 412]) {
    test(`hourly charts stay on a ${width}px screen`, async ({ page }) => {
      const hour = { requests: 900, hits: 600, renders: 150, redirects: 100, client_errors: 40, server_errors: 10, background_renders: 0 }
      const last = Date.UTC(2026, 11, 24, 12) / 1000
      await page.route('**/api/admin/stats/usage?*', (route) =>
        route.fulfill({
          json: {
            range: '24h',
            bucket_secs: 3600,
            tracking_since: last - 30 * 86400,
            totals: hour,
            buckets: Array.from({ length: 24 }, (_, i) => ({ start: last - (23 - i) * 3600, ...hour })),
            by_kind: { poster: hour, logo: zero, backdrop: zero, episode: zero },
            upstream: [],
            keyed_requests: 0,
            api_keys: [],
          },
        }),
      )
      await page.setViewportSize({ width, height: 800 })
      await page.goto('/admin/stats?range=24h')
      const chart = page.getByRole('group', { name: 'Requests over time' }).first()
      const tooltip = chart.getByTestId('chart-tooltip')
      const plot = chart.getByTestId('plot')
      await plot.press('Home')
      for (let i = 0; i < 24; i++) {
        await expect(tooltip).toBeVisible()
        const box = (await tooltip.boundingBox())!
        expect(box.x, `left of bar ${i}`).toBeGreaterThanOrEqual(0)
        expect(box.x + box.width, `right of bar ${i}`).toBeLessThanOrEqual(width)
        await plot.press('ArrowRight')
      }

      const labels = await chart
        .getByTestId('axis-label')
        .evaluateAll((all) => all.map((label) => label.getBoundingClientRect()).map(({ left, right }) => ({ left, right })))
      expect(labels.length).toBeGreaterThan(2)
      labels.slice(1).forEach((label, i) => expect(label.left).toBeGreaterThan(labels[i]!.right))
    })
  }

  test('words the figures for a server that leaves caching to a CDN', async ({ page }) => {
    await mockUsage(page, { external_cache_only: true })
    await page.route('**/api/admin/stats/cache', async (route) => {
      const response = await route.fetch()
      const by_kind = { poster: 3, logo: 0, backdrop: 0, episode: 0 }
      await route.fulfill({ json: { ...(await response.json()), by_kind, external_cache_only: true } })
    })
    await page.setViewportSize({ width: 375, height: 800 })
    await page.goto('/admin/stats')
    await expect(page.getByTestId('figure-hit-rate')).toContainText('Server memory only, without CDN hits')
    await expect(page.getByRole('list', { name: 'Legend' }).first()).toContainText('From memory')
    await expect(page.getByRole('heading', { name: 'Images on record', level: 2 })).toBeVisible()
    await expect(page.getByTestId('generated-at')).toContainText('whether or not the CDN still has them')
    await expect(page.getByRole('heading', { name: 'First rendered' })).toBeVisible()
    await expect(page.getByText(/from cache|still in the cache/i)).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(375)
  })

  test('fits a phone', async ({ page }) => {
    await mockUsage(page)
    await page.setViewportSize({ width: 375, height: 800 })
    await page.goto('/admin/stats')
    await expect(page.getByTestId('figure-requests')).toContainText('700')
    await expect(page.getByTestId('generated-at')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(375)
  })
})
