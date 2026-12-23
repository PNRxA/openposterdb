import { test, expect } from '@playwright/test'
import { mockImageList } from './helpers'

test.describe('posters page', () => {
  test.beforeEach(async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)

    await page.getByRole('link', { name: /^Posters/ }).click()
    await expect(page).toHaveURL(/\/admin\/posters/)
  })

  test('shows table headers', async ({ page }) => {
    await mockImageList(page, 'posters', 60)
    await page.reload()
    for (const name of ['Poster', 'ID', 'Badges', 'Updated']) {
      await expect(page.getByRole('columnheader', { name, exact: true })).toBeVisible()
    }
    // The remaining columns need a wider window.
    await page.setViewportSize({ width: 1800, height: 900 })
    for (const name of ['Type', 'Size', 'Release date', 'Created']) {
      await expect(page.getByRole('columnheader', { name, exact: true })).toBeVisible()
    }
  })

  test('shows poster count', async ({ page }) => {
    await expect(page.getByTestId('cached-total')).toHaveText(/^[\d,]+ cached$/, { timeout: 15_000 })
  })

  test('has refresh button', async ({ page }) => {
    await expect(page.locator('button:has-text("Refresh")')).toBeVisible()
  })

  test('has pagination controls', async ({ page }) => {
    await mockImageList(page, 'posters', 60)
    await page.reload()
    await expect(page.getByText('1 to 50 of 60 posters')).toBeVisible()
    await expect(page.getByText('Page 1 of 2')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Previous page' })).toBeDisabled()

    await page.getByRole('button', { name: 'Next page' }).click()
    await expect(page).toHaveURL(/page=2/)
    await expect(page.getByText('51 to 60 of 60 posters')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Next page' })).toBeDisabled()

    await page.goBack()
    await expect(page.getByText('Page 1 of 2')).toBeVisible()
  })

  test('searching without matches offers to clear the filters', async ({ page }) => {
    await page.getByLabel('Find an ID').fill('no-such-title')
    await expect(page).toHaveURL(/q=no-such-title/)
    await expect(page.getByText('No posters match these filters.')).toBeVisible()

    await page.getByRole('button', { name: 'Clear filters' }).click()
    await expect(page).toHaveURL(/\/admin\/posters$/)
    await expect(page.getByLabel('Find an ID')).toHaveValue('')
  })

  test('has fetch button', async ({ page }) => {
    await expect(page.locator('button:has-text("Fetch")')).toBeVisible()
  })

  test('fetch button opens modal with form', async ({ page }) => {
    await page.click('button:has-text("Fetch")')
    await expect(page.getByRole('heading', { name: 'Fetch poster' })).toBeVisible()
    const modal = page.getByRole('dialog')
    await expect(modal.getByText('ID type')).toBeVisible()
    await expect(modal.getByText('ID value')).toBeVisible()
    await expect(modal.getByTestId('fetch-id-type-select')).toBeVisible()
    await expect(modal.locator('input[placeholder="e.g. tt1234567"]')).toBeVisible()
  })

  test('fetch modal has correct id type options', async ({ page }) => {
    await page.click('button:has-text("Fetch")')
    const trigger = page.getByTestId('fetch-id-type-select')
    await expect(trigger).toContainText('IMDb')
    await trigger.click()
    await expect(page.getByRole('option', { name: 'IMDb' })).toBeVisible()
    await expect(page.getByRole('option', { name: 'TMDb' })).toBeVisible()
    await expect(page.getByRole('option', { name: 'TVDB' })).toBeVisible()
    await page.keyboard.press('Escape')
  })

  test('fetch submit button is disabled when input is empty', async ({ page }) => {
    await page.click('button:has-text("Fetch")')
    const submitButton = page.locator('button[type="submit"]:has-text("Fetch")')
    await expect(submitButton).toBeDisabled()
  })

  test('fetch submit button is enabled when input has value', async ({ page }) => {
    await page.click('button:has-text("Fetch")')
    await page.fill('input[placeholder="e.g. tt1234567"]', 'tt0111161')
    const submitButton = page.locator('button[type="submit"]:has-text("Fetch")')
    await expect(submitButton).toBeEnabled()
  })

  test('selecting rows opens the bulk bar, and paging clears it', async ({ page }) => {
    await mockImageList(page, 'posters', 60)
    await page.reload()
    await page.getByRole('checkbox', { name: 'Select tt0000001', exact: true }).click()
    await expect(page.getByText('1 selected')).toBeVisible()
    await page.getByRole('checkbox', { name: 'Select all on this page' }).click()
    await expect(page.getByText('50 selected')).toBeVisible()

    await page.getByRole('button', { name: 'Next page' }).click()
    await expect(page.getByTestId('bulk-bar')).toBeHidden()
  })

  test('refetch purges the title before fetching it, after a confirmation', async ({ page }) => {
    await mockImageList(page, 'posters', 1)
    const calls: string[] = []
    await page.route('**/api/admin/posters/imdb/tt0000001', (route) => {
      calls.push('purge')
      return route.fulfill({ json: { ok: true } })
    })
    await page.route('**/api/admin/posters/imdb/tt0000001/fetch', (route) => {
      calls.push('fetch')
      return route.fulfill({ json: {} })
    })
    await page.reload()
    await page.getByRole('checkbox', { name: 'Select tt0000001', exact: true }).click()
    await page.getByTestId('bulk-bar').getByRole('button', { name: 'Refetch' }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByText('global default settings')).toBeVisible()
    expect(calls).toEqual([])
    await dialog.getByRole('button', { name: 'Refetch 1 title' }).click()
    await expect(page.getByText('Refetched imdb/tt0000001.')).toBeVisible()
    expect(calls).toEqual(['purge', 'fetch'])
  })

  test('grid view and filters survive a reload', async ({ page }) => {
    await mockImageList(page, 'posters', 3)
    await page.reload()
    await page.getByRole('radio', { name: 'Grid' }).click()
    await page.getByTestId('filter-size').click()
    // Posters have no small size.
    await expect(page.getByRole('option')).toHaveText(['All', 'Medium', 'Large', 'Very large'])
    await page.getByRole('option', { name: 'Large', exact: true }).click()
    await expect(page).toHaveURL(/view=grid/)
    await expect(page).toHaveURL(/size=large/)
    await page.reload()
    await expect(page.getByRole('radio', { name: 'Grid' })).toBeChecked()
    await expect(page.getByTestId('filter-size')).toContainText('Large')
    await expect(page.getByRole('button', { name: 'View poster tt0000001', exact: true })).toBeVisible()
  })
})
