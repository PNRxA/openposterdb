import { test, expect } from '@playwright/test'

test.describe('landing page', () => {
  test('unauthenticated user sees landing page at /', async ({ page, request }) => {
    // Ensure admin exists so we don't get redirected to /setup
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/')
    await expect(page.locator('h1')).toContainText('OpenPosterDB')
    await expect(page.getByText('Self-hosted posters, logos and backdrops')).toBeVisible()
  })

  test('landing page has sign in link that navigates to /login', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/')
    const signInLink = page.getByRole('banner').getByRole('link', { name: 'Sign in' })
    await expect(signInLink).toBeVisible()
    await signInLink.click()
    await expect(page).toHaveURL(/\/login/)
  })

  test('landing page has GitHub link', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/')
    const ghLink = page.getByRole('banner').getByRole('link', { name: 'GitHub' })
    await expect(ghLink).toBeVisible()
    await expect(ghLink).toHaveAttribute('href', /github\.com/)
  })

  test('landing page shows its sections and features', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/')
    for (const name of ['Posters', 'Backdrops', 'Logos', 'Episodes', 'Rating sources', 'Connect your media server', 'Host it yourself', 'Acknowledgements']) {
      await expect(page.getByRole('heading', { name, exact: true })).toBeVisible()
    }
    await expect(page.getByText('Create and manage API keys')).toBeVisible()
    await expect(page.getByText('Images are kept in memory and on disk')).toBeVisible()
    await expect(page.getByText('Drop-in replacement for RPDB with full API compatibility')).toBeVisible()
  })

  test('URL builder follows its options', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/')
    const url = page.getByTestId('builder-url')
    await expect(url).toContainText('/imdb/poster-default/tt0010323.jpg?position=')

    await page.getByTestId('builder-label-style').getByRole('radio', { name: 'Text' }).click()
    await expect(url).toContainText('label_style=t')
    await page.getByTestId('builder-badge-size').getByRole('radio', { name: 'Extra large' }).click()
    await expect(url).toContainText('badge_size=xl')
    await page.getByTestId('builder-image-type').getByRole('radio', { name: 'Logo' }).click()
    await expect(url).toContainText('/logo-default/tt0010323.png')

    await page.locator('#builder-id-value').fill('nope')
    await expect(page.getByText('IMDb IDs look like')).toBeVisible()
  })

  test('a link to a section opens there', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/#host')
    await expect(page.getByRole('heading', { name: 'Host it yourself' })).toBeInViewport()
  })

  test('the phone menu jumps to a section and stays there', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/')
    await page.getByRole('button', { name: 'Menu' }).click()
    await page.getByRole('menuitem', { name: 'Self-host' }).click()
    await expect(page.getByRole('menu')).toHaveCount(0)
    await expect(page.getByRole('heading', { name: 'Host it yourself' })).toBeInViewport()
  })

  test('authenticated admin visiting / gets redirected to /admin', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/login')
    await page.fill('#username', 'admin')
    await page.fill('#password', 'testpassword123')
    await page.click('button[type="submit"]')
    await expect(page).toHaveURL(/\/admin/)

    // Navigate back to / — should redirect to /admin
    await page.goto('/')
    await expect(page).toHaveURL(/\/admin/)
  })

  test('login page has back to home link', async ({ page, request }) => {
    await request.post('/api/auth/setup', {
      data: { username: 'admin', password: 'testpassword123' },
    })

    await page.goto('/login')
    const backLink = page.locator('a:has-text("Back to home")')
    await expect(backLink).toBeVisible()
    await backLink.click()
    await expect(page.locator('h1')).toContainText('OpenPosterDB')
  })
})
