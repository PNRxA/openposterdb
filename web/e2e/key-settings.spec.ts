import { test, expect, type Page } from '@playwright/test'

const openTab = (page: Page, name: string) => page.getByRole('tab', { name }).click()

test.describe('key settings (self-service)', () => {
  /** Ensure admin exists and return an admin JWT token. */
  async function ensureAdmin(request: any): Promise<string> {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })
    const loginRes = await request.post('/api/auth/login', {
      data: { username: 'admin', password: 'testpassword123' },
    })
    const { token } = await loginRes.json()
    return token
  }

  /** Create admin + API key, login with key via UI. */
  async function loginWithApiKey(
    page: any,
    request: any,
  ): Promise<string> {
    const token = await ensureAdmin(request)

    const keyRes = await request.post('/api/keys', {
      headers: { Authorization: `Bearer ${token}` },
      data: { name: 'settings-test-key' },
    })
    const keyData = await keyRes.json()
    const apiKey = keyData.key

    // Login via UI with API key
    await page.goto('/login')
    await page.getByRole('radio', { name: 'API key' }).click()
    await page.fill('#apikey', apiKey)
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/key-settings/)

    return apiKey
  }

  test('displays settings form with defaults', async ({ page, request }) => {
    // Ensure global settings are at a known state (other tests may change them)
    const adminToken = await ensureAdmin(request)
    await request.put('/api/admin/settings', {
      headers: {
        Authorization: `Bearer ${adminToken}`,
        'Content-Type': 'application/json',
      },
      data: { image_source: 't' },
    })

    await loginWithApiKey(page, request)

    await expect(page.locator('h1')).toContainText('Image settings')
    await expect(page.locator('text=settings-test-key')).toBeVisible()

    // Settings form should be present with the fanart switch
    await expect(page.getByTestId('fanart')).toBeVisible()
  })

  test('auto-saves and shows confirmation', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    // Change a setting to trigger auto-save
    await page.getByTestId('fanart').click()

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })
  })

  test('language and textless options are always enabled', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await expect(page.getByTestId('lang-select')).toBeEnabled()
    await openTab(page, 'Poster')
    await expect(page.getByTestId('textless')).toBeEnabled()
  })

  test('settings persist after auto-save and reload', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    // Enable fanart
    await page.getByTestId('fanart').click()

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Reload
    await page.reload()
    await expect(page.locator('h1')).toContainText('Image settings')

    // Settings should persist
    await expect(page.getByTestId('fanart')).toBeChecked()
  })

  test('rating order section is visible', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await expect(page.locator('text=Rating order')).toBeVisible()
  })

  test('rating limit defaults to 3', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await openTab(page, 'Poster')
    const limitInput = page.locator('#ratings-limit-self')
    await expect(limitInput).toBeVisible()
    await expect(limitInput).toHaveValue('3')
  })

  test('rating sources can be excluded', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await expect(page.getByTestId('source-rt')).toBeVisible()
    await expect(page.getByTestId('source-rt')).toBeChecked()
  })

  test('reset to defaults works', async ({ page, request }) => {
    // Ensure global settings are at a known state before testing reset.
    // Other tests (e.g. settings.spec.ts) may change global poster_source,
    // which would make the post-reset value unpredictable.
    const adminToken = await ensureAdmin(request)
    await request.put('/api/admin/settings', {
      headers: {
        Authorization: `Bearer ${adminToken}`,
        'Content-Type': 'application/json',
      },
      data: { image_source: 't' },
    })

    await loginWithApiKey(page, request)

    // Global is now "tmdb", key has no overrides → fanart should be unchecked
    await expect(page.getByTestId('fanart')).not.toBeChecked()

    // Enable fanart — auto-save triggers
    await page.getByTestId('fanart').click()
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Wait for "Using defaults" badge to disappear (confirms custom settings saved)
    await expect(page.locator('text=Using defaults')).not.toBeVisible()

    // Reset to defaults
    await page.locator('button:has-text("Reset to defaults")').click()

    // Should be back to global default (fanart unchecked)
    await expect(page.locator('text=Using defaults')).toBeVisible({ timeout: 10000 })
    await expect(page.getByTestId('fanart')).not.toBeChecked()
  })

  test('reset to defaults does not trigger a spurious auto-save', async ({ page, request }) => {
    const adminToken = await ensureAdmin(request)
    await request.put('/api/admin/settings', {
      headers: {
        Authorization: `Bearer ${adminToken}`,
        'Content-Type': 'application/json',
      },
      data: { image_source: 't' },
    })

    await loginWithApiKey(page, request)

    // Change a setting so we have custom overrides
    await page.getByTestId('fanart').click()
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })
    await expect(page.locator('text=Using defaults')).not.toBeVisible()

    // Start tracking network requests after clicking reset
    const requestsAfterReset: string[] = []
    await page.route('**/api/key/me/settings', (route) => {
      requestsAfterReset.push(route.request().method())
      route.continue()
    })

    // Click reset
    await page.locator('button:has-text("Reset to defaults")').click()

    // Should show "Using defaults" badge
    await expect(page.locator('text=Using defaults')).toBeVisible({ timeout: 10000 })

    // Wait for any auto-save to fire
    await page.waitForTimeout(1000)

    // Should have seen DELETE + GET, but no PUT
    const putCount = requestsAfterReset.filter(m => m === 'PUT').length
    expect(putCount).toBe(0)
  })

  test('poster position picker is visible', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await openTab(page, 'Poster')
    await expect(page.locator('text=Badge position')).toBeVisible()
    await expect(page.getByTestId('poster-position')).toBeVisible()
  })

  test('badge direction shows the default', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await openTab(page, 'Poster')
    await expect(page.getByTestId('poster-badge-direction')).toBeVisible()
    await expect(page.getByTestId('poster-badge-direction-d')).toBeChecked()
  })

  test('badge direction persists after change and reload', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await openTab(page, 'Poster')
    await page.getByTestId('poster-badge-direction-h').click()

    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    await page.reload()
    await expect(page.locator('h1')).toContainText('Image settings')
    await expect(page.getByTestId('poster-badge-direction-h')).toBeChecked()
  })

  test('label styles default to official', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    for (const kind of ['Poster', 'Logo', 'Backdrop']) {
      await openTab(page, kind)
      await expect(page.getByTestId(`${kind.toLowerCase()}-label-style-o`)).toBeChecked()
    }
  })

  test('label style persists after change and reload', async ({ page, request }) => {
    await loginWithApiKey(page, request)

    await openTab(page, 'Poster')
    await page.getByTestId('poster-label-style-t').click()

    // Wait for auto-save confirmation
    await expect(page.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Reload and verify persistence
    await page.reload()
    await expect(page.locator('h1')).toContainText('Image settings')

    await expect(page.getByTestId('poster-label-style-t')).toBeChecked()
  })
})
