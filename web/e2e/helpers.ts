import type { Page, Route } from '@playwright/test'

/** Helper to select a value in a shadcn-vue Select component by its trigger locator. */
export async function selectOption(page: any, trigger: any, optionName: string) {
  await trigger.click()
  await page.getByRole('option', { name: optionName, exact: true }).click()
}

/** Serve an image list with `total` made-up rows, as the test database may be empty. */
export async function mockImageList(page: Page, kind: string, total: number) {
  await page.route(`**/api/admin/${kind}?*`, (route: Route) => {
    const params = new URL(route.request().url()).searchParams
    const pageNumber = Number(params.get('page') ?? 1)
    const pageSize = Number(params.get('page_size') ?? 50)
    const first = (pageNumber - 1) * pageSize
    const items = Array.from({ length: Math.max(0, Math.min(pageSize, total - first)) }, (_, i) => ({
      cache_key: `imdb/tt${String(first + i + 1).padStart(7, '0')}@ir.pbc.sh.lo.dd.bm.shr.bgd.zm`,
      release_date: '1927-01-10',
      created_at: 1_700_000_000,
      updated_at: 1_700_000_000,
    }))
    return route.fulfill({ json: { items, total, page: pageNumber, page_size: pageSize } })
  })
}
