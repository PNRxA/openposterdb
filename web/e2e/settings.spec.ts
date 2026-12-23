import { test, expect, type Page } from '@playwright/test'

const openTab = (page: Page, name: string) => page.getByRole('tab', { name }).click()

test.describe('settings', () => {
  test.beforeEach(async ({ page, request }) => {
    // Ensure admin exists and login
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    const loginRes = await request.post('/api/auth/login', {
      data: { username: 'admin', password: 'testpassword123' },
    })
    const { token } = await loginRes.json()

    // Reset settings to defaults so tests start from a known state
    await request.put('/api/admin/settings', {
      headers: { Authorization: `Bearer ${token}` },
      data: { image_source: 't' },
    })

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)

    // Navigate to Settings page
    await page.getByRole('link', { name: 'Settings' }).click()
    await expect(page).toHaveURL(/\/admin\/settings/)
  })

  test('settings page loads with heading', async ({ page }) => {
    await expect(page.locator('h1')).toContainText('Settings')
    await expect(page.locator('text=Used by every API key without its own settings')).toBeVisible()
  })

  test('fanart switch is visible', async ({ page }) => {
    await expect(page.getByTestId('fanart')).toBeVisible()
  })

  test('language and textless options are always enabled', async ({ page }) => {
    await expect(page.getByTestId('lang-select')).toBeVisible()
    await expect(page.getByTestId('lang-select')).toBeEnabled()
    await openTab(page, 'Poster')
    await expect(page.getByTestId('textless')).toBeVisible()
    await expect(page.getByTestId('textless')).toBeEnabled()
  })

  test('enabling fanart auto-saves', async ({ page }) => {
    await page.getByTestId('fanart').click()

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })
  })

  test('fanart options persist after auto-save and reload', async ({ page }) => {
    // Enable fanart and textless
    await page.getByTestId('fanart').click()
    await openTab(page, 'Poster')
    await page.getByTestId('textless').click()

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Reload page
    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')

    // Fanart and textless should be checked
    await expect(page.getByTestId('textless')).toBeChecked()
    await openTab(page, 'General')
    await expect(page.getByTestId('fanart')).toBeChecked()
  })

  test('refresh button is visible and clickable', async ({ page }) => {
    const refreshButton = page.locator('button:has-text("Refresh")')
    await expect(refreshButton).toBeVisible()

    await refreshButton.click()
    await expect(refreshButton).toBeVisible()
  })

  test('rating order section is visible', async ({ page }) => {
    await expect(page.locator('text=Rating order')).toBeVisible()
  })

  test('rating limit input defaults to 3', async ({ page }) => {
    await openTab(page, 'Poster')
    const limitInput = page.locator('#ratings-limit-global')
    await expect(limitInput).toBeVisible()
    await expect(limitInput).toHaveValue('3')
  })

  test('all 10 rating sources are listed in order', async ({ page }) => {
    const ratingSection = page.getByTestId('rating-sources')
    for (const label of ['IMDb', 'TMDB', 'Rotten Tomatoes (Critics)', 'Rotten Tomatoes (Audience)', 'Metacritic', 'Trakt', 'Letterboxd', 'MyAnimeList', 'MDBList', 'Roger Ebert']) {
      await expect(ratingSection.getByText(label, { exact: true })).toBeVisible()
    }
  })

  test('rating settings persist after auto-save and reload', async ({ page }) => {
    // Change limit to a non-default value
    await openTab(page, 'Poster')
    const limitInput = page.locator('#ratings-limit-global')
    await limitInput.fill('5')

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Reload
    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')

    // Limit should be preserved
    await expect(page.locator('#ratings-limit-global')).toHaveValue('5')
  })

  test('every rating source has a switch to exclude it', async ({ page }) => {
    await expect(page.getByTestId('rating-sources').getByRole('switch')).toHaveCount(10)
    await expect(page.getByTestId('source-rt')).toBeVisible()
    await expect(page.getByTestId('source-mal')).toBeVisible()
  })

  test('excluding a rating persists after auto-save and reload', async ({ page }) => {
    const showRt = page.getByTestId('source-rt')
    await expect(showRt).toBeChecked()

    // Exclude Rotten Tomatoes (Critics) — the scenario from issue #17
    await showRt.click()
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')

    // Exclusion should be preserved across reload
    await expect(page.getByTestId('source-rt')).not.toBeChecked()
  })

  test('sidebar navigation to settings works', async ({ page }) => {
    // Navigate away
    await page.getByRole('link', { name: 'Dashboard' }).click()
    await expect(page).toHaveURL(/\/admin$/)

    // Navigate back via sidebar
    await page.getByRole('link', { name: 'Settings' }).click()
    await expect(page).toHaveURL(/\/admin\/settings/)
  })

  test('preview section is visible', async ({ page }) => {
    const previewImg = page.locator('img[alt="Poster preview"]')
    await expect(previewImg).toBeVisible()
  })

  test('preview image loads as valid image', async ({ page }) => {
    const previewImg = page.locator('img[alt="Poster preview"]')
    await expect(previewImg).toBeVisible()

    // Preview uses blob URLs fetched with auth — wait for image to load
    await expect(previewImg).toHaveJSProperty('complete', true)
    const naturalWidth = await previewImg.evaluate((img: HTMLImageElement) => img.naturalWidth)
    expect(naturalWidth).toBeGreaterThan(0)
  })

  test('preview image uses blob URL (fetched with auth)', async ({ page }) => {
    const previewImg = page.locator('img[alt="Poster preview"]')
    await expect(previewImg).toBeVisible()

    const src = await previewImg.getAttribute('src')
    expect(src).toContain('blob:')
  })

  test('preview updates when ratings limit changes', async ({ page }) => {
    const previewImg = page.locator('img[alt="Poster preview"]')
    await expect(previewImg).toBeVisible()

    const initialSrc = await previewImg.getAttribute('src')

    // Read the current limit and change to a different value
    await openTab(page, 'Poster')
    const limitInput = page.locator('#ratings-limit-global')
    const currentValue = await limitInput.inputValue()
    const newValue = currentValue === '7' ? '2' : '7'
    await limitInput.fill(newValue)

    // Wait for network
    await page.waitForTimeout(1000)

    const newSrc = await previewImg.getAttribute('src')
    // Blob URL should change when preview is re-fetched
    expect(newSrc).not.toBe(initialSrc)
  })

  test('the open tab survives a reload', async ({ page }) => {
    await openTab(page, 'Backdrop')
    await expect(page).toHaveURL(/tab=backdrop/)
    await page.reload()
    await expect(page.getByRole('tab', { name: 'Backdrop' })).toHaveAttribute('aria-selected', 'true')
    await expect(page.locator('img[alt="Backdrop preview"]')).toBeVisible()
  })

  test('poster position picker shows the default', async ({ page }) => {
    await openTab(page, 'Poster')
    await expect(page.locator('text=Badge position')).toBeVisible()
    await expect(page.getByTestId('poster-position-bc')).toBeChecked()
  })

  test('poster position persists after change and reload', async ({ page }) => {
    await openTab(page, 'Poster')
    await page.getByTestId('poster-position-l').click()

    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')
    await expect(page.getByTestId('poster-position-l')).toBeChecked()
  })

  test('badge direction shows the default', async ({ page }) => {
    await openTab(page, 'Poster')
    await expect(page.getByTestId('poster-badge-direction')).toBeVisible()
    await expect(page.getByTestId('poster-badge-direction-d')).toBeChecked()
  })

  test('badge direction persists after change and reload', async ({ page }) => {
    await openTab(page, 'Poster')
    await page.getByTestId('poster-badge-direction-v').click()

    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')
    await expect(page.getByTestId('poster-badge-direction-v')).toBeChecked()
  })

  test('corner poster positions are available', async ({ page }) => {
    await openTab(page, 'Poster')
    const picker = page.getByTestId('poster-position')
    for (const name of ['Top left', 'Top right', 'Bottom left', 'Bottom right']) {
      await expect(picker.getByRole('radio', { name, exact: true })).toBeVisible()
    }
  })

  test('label styles default to official', async ({ page }) => {
    for (const kind of ['Poster', 'Logo', 'Backdrop']) {
      await openTab(page, kind)
      await expect(page.getByTestId(`${kind.toLowerCase()}-label-style-o`)).toBeChecked()
    }
  })

  test('label style persists after change and reload', async ({ page }) => {
    await openTab(page, 'Poster')
    await page.getByTestId('poster-label-style-t').click()

    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    await page.reload()
    await expect(page.locator('h1')).toContainText('Settings')
    await expect(page.getByTestId('poster-label-style-t')).toBeChecked()
  })

  test('two open pages keep each other\'s changes', async ({ page, context }) => {
    const other = await context.newPage()
    await other.goto('/admin/settings?tab=poster')
    await expect(other.getByTestId('textless')).not.toBeChecked()

    const saved = (p: Page) => p.waitForResponse((r) => r.url().endsWith('/api/admin/settings') && r.request().method() !== 'GET')
    const [first] = await Promise.all([saved(page), page.getByTestId('fanart').click()])
    expect(first.request().postDataJSON()).toEqual({ image_source: 'f' })

    // This page still has the old image source.
    const [second] = await Promise.all([saved(other), other.getByTestId('textless').click()])
    expect(await second.json()).toMatchObject({ image_source: 'f', textless: true })
    await openTab(other, 'General')
    await expect(other.getByTestId('fanart')).toBeChecked()

    // Coming back to the first page shows what the other one saved.
    await openTab(page, 'Poster')
    await expect(page.getByTestId('textless')).not.toBeChecked()
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect(page.getByTestId('textless')).toBeChecked()

    await page.reload()
    await expect(page.getByTestId('textless')).toBeChecked()
    await openTab(page, 'General')
    await expect(page.getByTestId('fanart')).toBeChecked()
  })
})
