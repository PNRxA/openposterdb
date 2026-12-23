import { test, expect } from '@playwright/test'

test.describe('dashboard', () => {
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

  test('shows the figures', async ({ page }) => {
    const figures = page.locator('dl > div')
    await expect(figures).toHaveCount(6)
    for (const label of [
      'Total images',
      'API keys',
      'Memory cache entries',
      'ID cache entries',
      'Ratings cache entries',
      'Image cache',
    ]) {
      const figure = figures.filter({ has: page.getByText(label, { exact: true }) })
      await expect(figure).toBeVisible()
      await expect(figure.locator('dd')).toHaveText(/^[\d,]+( MB)?$/)
    }
  })

  test('shows a total and a link per image type', async ({ page }) => {
    for (const kind of ['poster', 'logo', 'backdrop', 'episode']) {
      await expect(page.getByTestId(`total-${kind}`)).toHaveText(/^[\d,]+$/)
      await expect(page.getByRole('link', { name: `View all ${kind}s` })).toBeVisible()
    }
    await page.getByRole('link', { name: 'View all backdrops' }).click()
    await expect(page).toHaveURL(/\/admin\/backdrops$/)
  })

  test('refresh button fetches new data', async ({ page }) => {
    await expect(page.getByText('Total images')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Refresh' })).toBeEnabled()

    const stats = page.waitForResponse('**/api/admin/stats')
    await page.getByRole('button', { name: 'Refresh' }).click()
    expect((await stats).ok()).toBe(true)
    await expect(page.getByRole('button', { name: 'Refresh' })).toBeVisible()
  })

  test('clicking OpenPosterDB title navigates to dashboard', async ({ page }) => {
    // Navigate away first
    await page.getByRole('link', { name: /^Posters/ }).click()
    await expect(page).toHaveURL(/\/admin\/posters/)

    // Click the title
    await page.click('text=OpenPosterDB')
    await expect(page).toHaveURL(/\/admin$/)
  })

  test('sidebar navigation works', async ({ page }) => {
    // Navigate to Posters
    await page.getByRole('link', { name: /^Posters/ }).click()
    await expect(page).toHaveURL(/\/admin\/posters/)

    // Navigate to API Keys
    await page.getByRole('link', { name: /^API keys/ }).click()
    await expect(page).toHaveURL(/\/admin\/keys/)

    // Navigate back to Dashboard
    await page.getByRole('link', { name: /^Dashboard/ }).click()
    await expect(page).toHaveURL(/\/admin$/)
  })

  test('the tablet rail expands over the page', async ({ page }) => {
    await page.setViewportSize({ width: 820, height: 1180 })
    const expand = page.getByRole('button', { name: 'Expand sidebar' })
    const sheet = page.getByRole('dialog', { name: 'Menu' })
    const main = page.locator('main')
    // The sidebar animates down to its 68px rail after the resize.
    await expect.poll(async () => (await main.boundingBox())?.x).toBe(68)
    const before = await main.boundingBox()

    await expand.click()
    await expect(sheet.getByRole('link', { name: /^Posters/ })).toBeVisible()
    expect(await main.boundingBox()).toEqual(before)
    await page.keyboard.press('Escape')
    await expect(sheet).toBeHidden()
    await expect(expand).toBeFocused()

    await page.keyboard.press('Control+b')
    await sheet.getByRole('link', { name: /^Posters/ }).click()
    await expect(page).toHaveURL(/\/admin\/posters/)
    await expect(sheet).toBeHidden()

    // Tapping the dimmed page closes it too, and so does leaving this width.
    await expand.click()
    await expect(sheet).toBeVisible()
    await page.mouse.click(700, 600)
    await expect(sheet).toBeHidden()
    await expand.click()
    await expect(sheet).toBeVisible()
    await page.setViewportSize({ width: 1280, height: 800 })
    await expect(sheet).toBeHidden()
    await expect(page.getByRole('button', { name: 'Collapse sidebar' })).toBeVisible()
  })
})
