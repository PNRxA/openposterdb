import { test, expect, type Page } from '@playwright/test'

const zero = { requests: 0, hits: 0, renders: 0, redirects: 0, client_errors: 0, server_errors: 0, background_renders: 0 }

/** Made-up figures from Cloudflare for `days`, fetched up to noon of the last one. */
function cdn(days: number, changes: object = {}) {
  const today = Date.UTC(2026, 11, 24) / 1000
  const none = { hits: 0, bytes: 0 }
  const totals = { hits: 760 * days, bytes: 120_000_000 * days }
  const combined = { cdn_hits: 760 * days, server_hits: 60 * days, renders: 20 * days }
  const nothing = { cdn_hits: 0, server_hits: 0, renders: 0 }
  return {
    fetched_at: today + 12.25 * 3600,
    error: null,
    backfilling: false,
    since: today - 60 * 86400,
    until: today + 12 * 3600,
    missing_hours: 0,
    totals,
    buckets: Array.from({ length: days }, (_, i) => ({ start: today - (days - 1 - i) * 86400, hits: 760, bytes: 120_000_000 })),
    by_kind: { poster: totals, logo: none, backdrop: none, episode: none },
    combined: {
      ...combined,
      since: today - (days - 1) * 86400,
      by_kind: { poster: combined, logo: nothing, backdrop: nothing, episode: nothing },
    },
    ...changes,
  }
}
const NO_CDN = {
  fetched_at: null,
  since: null,
  until: null,
  combined: null,
  totals: { hits: 0, bytes: 0 },
}

/** Made-up usage, as the test server may not have counted anything yet. With `cdnChanges`, it has figures from Cloudflare too. */
async function mockUsage(page: Page, mode: { external_cache_only?: boolean; cdn?: null } = {}, cdnChanges?: object) {
  const today = Math.floor(Date.UTC(2026, 11, 24) / 1000)
  await page.route('**/api/admin/stats/usage?*', (route) => {
    const range = new URL(route.request().url()).searchParams.get('range')!
    const days = range === '30d' ? 30 : 7
    const day = { ...zero, requests: 100, hits: 60, renders: 20, redirects: 15, client_errors: 4, server_errors: 1 }
    const totals = Object.fromEntries(Object.entries(day).map(([key, value]) => [key, value * days]))
    return route.fulfill({
      json: {
        ...mode,
        ...(cdnChanges && { cdn: cdn(days, cdnChanges) }),
        range,
        bucket_secs: 86400,
        tracking_since: today - 365 * 86400,
        totals,
        buckets: Array.from({ length: days }, (_, i) => ({ start: today - (days - 1 - i) * 86400, ...day })),
        by_kind: { poster: totals, logo: zero, backdrop: zero, episode: zero },
        upstream: [{ service: 'tmdb', calls: 200, errors: 10 }],
        api_keys: [{ id: 0, name: 'Free key', requests: 50 }],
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

  test('mentions no figures from the CDN unless the server has them', async ({ page }) => {
    await mockUsage(page, { cdn: null })
    await page.goto('/admin/stats')
    await expect(page.getByTestId('figure-requests')).toContainText('700105 of them redirects')
    await expect(page.getByTestId('usage-note')).toContainText('Requests that a CDN answers never reach this server and are not counted.')
    await expect(page.getByText('From the CDN')).toHaveCount(0)
    await expect(page.getByRole('heading', { name: 'CDN' })).toHaveCount(0)
  })

  test('shows requests at the CDN and the server together for the chosen range', async ({ page }) => {
    await mockUsage(page, {}, {})
    await page.goto('/admin/stats')
    const requests = page.getByTestId('figure-requests')
    await expect(requests).toContainText('≈ 5,915')
    await expect(requests).toContainText('≈ 5,320 answered by the CDN, 595 by the server')
    await expect(page.getByTestId('usage-note')).toContainText("105 redirects to the images' own addresses are not in the total.")
    await expect(page.getByTestId('figure-hit-rate')).toContainText('97.6%')
    await expect(page.getByTestId('figure-hit-rate')).toContainText('server alone 75%')

    const chart = page.getByRole('group', { name: 'Requests over time' }).first()
    await chart.getByTestId('plot').press('End')
    await expect(chart.getByTestId('chart-tooltip')).toContainText('760 From the CDN')
    await expect(chart.getByTestId('chart-tooltip')).toContainText('845Total')
    await expect(chart.getByTestId('chart-tooltip')).toContainText('15 Redirects (not in total)')
    // Each series has a color of its own.
    const colors = await chart
      .getByRole('list', { name: 'Legend' })
      .locator('li span')
      .evaluateAll((all) => all.map((swatch) => getComputedStyle(swatch).backgroundColor))
    expect(new Set(colors).size).toBe(6)
    expect(colors).not.toContain('rgba(0, 0, 0, 0)')

    const bandwidth = page.getByRole('group', { name: 'CDN bandwidth over time' }).first()
    await bandwidth.getByTestId('plot').press('End')
    await expect(bandwidth.getByTestId('chart-tooltip')).toContainText('120 MB')
    await expect(page.getByRole('group', { name: 'CDN bandwidth by image type' })).toContainText('840 MB')

    await page.getByRole('radio', { name: 'Last 30 days' }).click()
    await expect(requests).toContainText('≈ 25,350')
  })

  test("explains why Cloudflare gave no figures, and keeps the server's", async ({ page }) => {
    const error = { kind: 'unauthorized', at: Date.UTC(2026, 11, 24, 12) / 1000 }
    await mockUsage(page, {}, { error })
    await page.goto('/admin/stats')
    const alert = page.getByTestId('cdn-problem')
    await expect(alert).toContainText('CLOUDFLARE_ANALYTICS_TOKEN')
    await expect(page.getByTestId('figure-requests')).toContainText('≈ 5,915')

    await mockUsage(page, {}, { ...NO_CDN, error })
    await page.reload()
    await expect(alert).toContainText('requests that the CDN answers are missing below')
    await expect(page.getByTestId('figure-requests')).toHaveText('595')
  })

  test('says so while there is nothing from the CDN', async ({ page }) => {
    await mockUsage(page, {}, NO_CDN)
    await page.goto('/admin/stats')
    const note = page.getByTestId('usage-note')
    await expect(note).toContainText('the first figures from Cloudflare are being fetched')
    await expect(page.getByTestId('figure-requests')).toContainText('595')

    await mockUsage(page, {}, { ...NO_CDN, fetched_at: 1, until: 1 })
    await page.reload()
    await expect(note).toContainText('ENABLE_CDN_REDIRECTS')
    await expect(page.getByRole('heading', { name: 'CDN bandwidth over time' })).toHaveCount(0)
  })

  test('fits a phone with figures from the CDN', async ({ page }) => {
    await mockUsage(page, {}, { error: { kind: 'no_permission', at: Date.UTC(2026, 11, 24, 12) / 1000 }, missing_hours: 3 })
    await page.setViewportSize({ width: 375, height: 800 })
    await page.goto('/admin/stats')
    await expect(page.getByTestId('figure-requests')).toContainText('≈ 5,915')
    await expect(page.getByTestId('generated-at')).toBeVisible()
    const legend = page.getByRole('group', { name: 'Requests over time' }).first().getByRole('list', { name: 'Legend' })
    await expect(legend).toContainText('Redirects (not in total)')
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
