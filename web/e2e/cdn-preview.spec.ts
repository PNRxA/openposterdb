import { test, expect, type Page } from '@playwright/test'

/**
 * A server with EXTERNAL_CACHE_ONLY keeps no image files. The test backend does,
 * so the answers of such a server are mocked here.
 */
const PIXEL = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
)
const CDN_URL = '/c/0123456789abcdef0123456789abcdef/imdb/poster-default/tt0000001.jpg'
const CREATED = 1_700_000_000

test.describe('images that only the CDN has', () => {
  test.beforeEach(async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })
    await page.route('**/api/admin/posters?*', (route) =>
      route.fulfill({
        json: {
          items: [
            { cache_key: 'imdb/tt0000001@i.zm', release_date: null, created_at: CREATED, updated_at: CREATED, in_memory: false },
          ],
          total: 1,
          page: 1,
          page_size: 50,
        },
      }),
    )

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)
  })

  /** Returns the paths of all image requests, in order. */
  async function mockImage(page: Page, cdnUrl: string | null) {
    const calls: string[] = []
    page.on('request', (request) => {
      const { pathname, search } = new URL(request.url())
      if (pathname.startsWith('/c/') || pathname.startsWith('/api/admin/posters/')) calls.push(pathname + search)
    })
    await page.route('**/api/admin/posters/imdb/*/image*', (route) =>
      route.fulfill({
        status: 404,
        json: { error: 'not in memory', external_cache_only: true, cdn_url: cdnUrl, created_at: CREATED },
      }),
    )
    return calls
  }

  const thumb = (page: Page) => page.getByTestId('image-rows').locator('img')

  test('shows the copy of the CDN, as a thumbnail and opened with the keyboard', async ({ page }) => {
    const calls = await mockImage(page, CDN_URL)
    let headers: Record<string, string> = {}
    await page.route('**/c/**', (route) => {
      headers = route.request().headers()
      return route.fulfill({ contentType: 'image/png', body: PIXEL })
    })
    await page.goto('/admin/posters?view=grid')
    await expect(thumb(page)).toBeVisible()
    const chain = ['/api/admin/posters/imdb/tt0000001%40i.zm/image', CDN_URL]
    expect(calls).toEqual(chain)

    await page.getByRole('button', { name: 'View poster tt0000001', exact: true }).press('Enter')
    await expect(page.getByRole('dialog').getByRole('img')).toBeVisible()
    expect(calls).toEqual([...chain, ...chain])
    expect(headers.authorization).toBeUndefined()
  })

  test('has the server make the image again, and says so meanwhile', async ({ page }) => {
    // A page instead of the image, as from a proxy that knows no such address.
    await mockImage(page, CDN_URL)
    await page.route('**/c/**', (route) => route.fulfill({ contentType: 'text/html', body: '<p>Hello</p>' }))
    let finish = () => {}
    const finished = new Promise<void>((resolve) => (finish = resolve))
    await page.route('**/api/admin/posters/imdb/*/render', async (route) => {
      await finished
      await route.fulfill({ contentType: 'image/png', headers: { 'X-Image-Match': 'changed' }, body: PIXEL })
    })
    await page.goto('/admin/posters')
    await page.getByRole('button', { name: 'View poster' }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('status')).toContainText('The server is making this poster again.')

    await expect(thumb(page)).toHaveCount(0)

    finish()
    await expect(dialog.getByRole('img')).toBeVisible()
    await expect(thumb(page)).toBeVisible()
    await expect(dialog.getByRole('status')).toContainText('have changed since this image was made')
  })

  test('says so when the CDN has an older copy', async ({ page }) => {
    await mockImage(page, CDN_URL)
    await page.route('**/c/**', (route) =>
      route.fulfill({
        contentType: 'image/png',
        headers: { Date: new Date((CREATED - 3600) * 1000).toUTCString() },
        body: PIXEL,
      }),
    )
    await page.route('**/api/admin/posters/imdb/*/render', (route) =>
      route.fulfill({ contentType: 'image/png', headers: { 'X-Image-Match': 'exact' }, body: PIXEL }),
    )
    await page.goto('/admin/posters')
    await thumb(page).click()
    await expect(page.getByRole('dialog').getByRole('status')).toHaveText(
      'Made again just now. Ratings or artwork can differ from the copy users get. The CDN still has an older copy.',
    )
  })

  test("shows the server's message when it can't make the image again", async ({ page }) => {
    await mockImage(page, null)
    await page.route('**/api/admin/posters/imdb/*/render', (route) =>
      route.fulfill({ status: 400, json: { error: 'This image can not be made again.' } }),
    )
    await page.goto('/admin/posters')
    await page.getByTestId('thumb-missing').click()
    await expect(page.getByRole('dialog').getByRole('alert')).toHaveText('This image can not be made again.')
  })

  const ROWS = 50
  const mockLongList = (page: Page) =>
    page.route('**/api/admin/posters?*', (route) =>
      route.fulfill({
        json: {
          items: Array.from({ length: ROWS }, (_, i) => ({
            cache_key: `imdb/tt${String(i + 1).padStart(7, '0')}@i.zm`,
            release_date: null,
            created_at: CREATED,
            updated_at: CREATED,
            in_memory: false,
          })),
          total: ROWS,
          page: 1,
          page_size: ROWS,
        },
      }),
    )
  const row = (page: Page, id: string) => page.getByRole('row').filter({ hasText: id })

  test('makes the images of a long list as they scroll into view, a few at a time', async ({ page }) => {
    await mockLongList(page)
    await mockImage(page, null)
    let running = 0
    let most = 0
    let renders = 0
    await page.route('**/api/admin/posters/imdb/*/render', async (route) => {
      renders++
      most = Math.max(most, ++running)
      await new Promise((resolve) => setTimeout(resolve, 50))
      running--
      await route.fulfill({ contentType: 'image/png', headers: { 'X-Image-Match': 'exact' }, body: PIXEL })
    })
    await page.goto('/admin/posters')
    await expect(thumb(page).first()).toBeVisible()
    const last = row(page, 'tt0000050')
    await expect(last.locator('img')).toHaveCount(0)

    await last.scrollIntoViewIfNeeded()
    await expect(last.locator('img')).toBeVisible()
    expect(most).toBeLessThanOrEqual(3)
    expect(renders).toBeLessThan(ROWS)
  })

  test('does not hold up the rows in view for those that were scrolled past', async ({ page }) => {
    await mockLongList(page)
    await mockImage(page, null)
    let finish = () => {}
    const finished = new Promise<void>((resolve) => (finish = resolve))
    const rendered: string[] = []
    await page.route('**/api/admin/posters/imdb/*/render', async (route) => {
      rendered.push(route.request().url().match(/tt\d+/)![0])
      await finished
      await route.fulfill({ contentType: 'image/png', headers: { 'X-Image-Match': 'exact' }, body: PIXEL })
    })
    await page.goto('/admin/posters')
    await expect.poll(() => rendered.length).toBe(3)
    // The browser reports the rows in view in any order, so take one that is still waiting.
    const waiting = ['tt0000001', 'tt0000002', 'tt0000003', 'tt0000004'].find((id) => !rendered.includes(id))!
    const passed = row(page, waiting)
    await expect(passed.getByTestId('thumb-loading')).toBeVisible()

    const last = row(page, 'tt0000050')
    await last.scrollIntoViewIfNeeded()
    await expect(last.getByTestId('thumb-loading')).toBeVisible()
    await expect(passed.getByTestId('thumb-loading')).toHaveCount(0)
    finish()
    await expect(last.locator('img')).toBeVisible()
    expect(rendered).not.toContain(waiting)

    await passed.scrollIntoViewIfNeeded()
    await expect(passed.locator('img')).toBeVisible()
  })

  test('tries failed thumbnails again on Refresh', async ({ page }) => {
    await mockImage(page, null)
    let works = false
    await page.route('**/api/admin/posters/imdb/*/render', (route) =>
      works
        ? route.fulfill({ contentType: 'image/png', headers: { 'X-Image-Match': 'exact' }, body: PIXEL })
        : route.fulfill({ status: 502, json: { error: 'TMDB is down' } }),
    )
    await page.goto('/admin/posters')
    await expect(page.getByTestId('thumb-missing')).toBeVisible()
    works = true
    await page.getByRole('button', { name: 'Refresh' }).click()
    await expect(thumb(page)).toBeVisible()
  })
})
