import { test, expect, type Page } from '@playwright/test'

const row = (page: Page, name: string) =>
  page.getByTestId('api-key').filter({ has: page.getByText(name, { exact: true }) })

test.describe('api keys', () => {
  test.beforeEach(async ({ page, request }) => {
    // Ensure admin exists and login
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    const loginRes = await request.post('/api/auth/login', {
      data: { username: 'admin', password: 'testpassword123' },
    })
    const { token } = await loginRes.json()

    // Reset global settings to defaults so tests start from a known state
    await request.put('/api/admin/settings', {
      headers: { Authorization: `Bearer ${token}` },
      data: { image_source: 't' },
    })

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)

    // Navigate to API Keys page
    await page.getByRole('link', { name: 'API keys' }).click()
    await expect(page).toHaveURL(/\/admin\/keys/)
  })

  test('create a new API key and see its value', async ({ page }) => {
    await page.fill('input[placeholder*="Key name"]', 'test-key')
    await page.click('button:has-text("Create")')

    // Key value banner should appear
    await expect(page.getByTestId('new-key')).toBeVisible()
    await expect(page.getByTestId('new-key').locator('code')).toHaveText(/^[0-9a-f]{64}$/)
  })

  test('dismiss key banner', async ({ page }) => {
    await page.fill('input[placeholder*="Key name"]', 'dismiss-test')
    await page.click('button:has-text("Create")')

    await expect(page.getByTestId('new-key')).toBeVisible()
    await page.click('button:has-text("Dismiss")')
    await expect(page.getByTestId('new-key')).not.toBeVisible()
  })

  test('key appears in list with correct name', async ({ page }) => {
    await page.fill('input[placeholder*="Key name"]', 'my-prod-key')
    await page.click('button:has-text("Create")')

    // Key should appear in the list
    await expect(row(page, 'my-prod-key')).toBeVisible()
  })

  test('refresh button is visible and clickable', async ({ page }) => {
    const refreshButton = page.locator('button:has-text("Refresh")')
    await expect(refreshButton).toBeVisible()

    await refreshButton.click()

    // Button should still be present after refresh completes
    await expect(refreshButton).toBeVisible()
  })

  async function openSettings(page: Page, keyName: string) {
    await page.getByRole('button', { name: `Settings for ${keyName}` }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('tab', { name: 'Poster' })).toBeVisible()
    return dialog
  }

  async function closeDialog(page: Page) {
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click()
    await expect(page.getByRole('dialog')).not.toBeVisible()
  }

  /** Helper: create a key with a unique name and open its settings. */
  let settingsKeyCounter = 0
  async function createKeyAndOpenSettings(page: Page) {
    const keyName = `settings-key-${++settingsKeyCounter}-${Date.now()}`
    await page.fill('input[placeholder*="Key name"]', keyName)
    await page.click('button:has-text("Create")')
    await expect(row(page, keyName)).toBeVisible()
    await page.click('button:has-text("Dismiss")')

    const dialog = await openSettings(page, keyName)
    return { keyName, dialog }
  }

  test('per-key settings show the rating order and limit', async ({ page }) => {
    const { dialog } = await createKeyAndOpenSettings(page)

    await expect(dialog.locator('text=Rating order')).toBeVisible()
    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await expect(dialog.locator('text=Max ratings')).toBeVisible()
  })

  test('per-key rating limit defaults to 3', async ({ page }) => {
    const { dialog } = await createKeyAndOpenSettings(page)

    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await expect(dialog.getByTestId('ratings-limit')).toHaveValue('3')
  })

  test('per-key rating settings persist after auto-save', async ({ page }) => {
    const { keyName, dialog } = await createKeyAndOpenSettings(page)

    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await dialog.getByTestId('ratings-limit').fill('5')
    await expect(dialog.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Close and reopen the settings to verify persistence
    await closeDialog(page)
    await expect(row(page, keyName)).toContainText('Own settings')
    await openSettings(page, keyName)
    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await expect(dialog.getByTestId('ratings-limit')).toHaveValue('5')
  })

  test('per-key settings can be reset to the defaults', async ({ page }) => {
    const { keyName, dialog } = await createKeyAndOpenSettings(page)
    await expect(dialog.locator('text=Using defaults')).toBeVisible()

    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await dialog.getByTestId('ratings-limit').fill('5')
    await dialog.getByRole('button', { name: 'Reset to defaults' }).click()
    await expect(dialog.locator('text=Using defaults')).toBeVisible()
    await expect(dialog.getByTestId('ratings-limit')).toHaveValue('3')

    await closeDialog(page)
    await expect(row(page, keyName)).toContainText('Global defaults')
  })

  test('per-key label styles default to official', async ({ page }) => {
    const { dialog } = await createKeyAndOpenSettings(page)

    for (const kind of ['Poster', 'Logo', 'Backdrop']) {
      await dialog.getByRole('tab', { name: kind }).click()
      await expect(dialog.getByTestId(`${kind.toLowerCase()}-label-style-o`)).toBeChecked()
    }
  })

  test('per-key label style persists after auto-save', async ({ page }) => {
    const { keyName, dialog } = await createKeyAndOpenSettings(page)

    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await dialog.getByTestId('poster-label-style-t').click()
    await expect(dialog.locator('text=Saved')).toBeVisible({ timeout: 5000 })

    // Close and reopen the settings to verify persistence
    await closeDialog(page)
    await openSettings(page, keyName)
    await dialog.getByRole('tab', { name: 'Poster' }).click()
    await expect(dialog.getByTestId('poster-label-style-t')).toBeChecked()
  })

  test('delete a key removes it from list', async ({ page }) => {
    const name = `to-delete-${Date.now()}`
    await page.fill('input[placeholder*="Key name"]', name)
    await page.click('button:has-text("Create")')
    await expect(row(page, name)).toBeVisible()

    await page.getByRole('button', { name: `Delete ${name}` }).click()
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(row(page, name)).toBeVisible()

    await page.getByRole('button', { name: `Delete ${name}` }).click()
    await dialog.getByRole('button', { name: 'Delete key' }).click()
    await expect(row(page, name)).not.toBeVisible()
  })
})
