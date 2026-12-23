import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { get, setOnAuthFailure } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const json = (status: number, body: unknown = {}) =>
  ({ ok: status < 300, status, json: () => Promise.resolve(body) }) as Response

/** A server where only `valid` is accepted and each refresh token works once. */
function makeServer({ canRefresh = true } = {}) {
  const server = { valid: 'new', refreshes: 0, held: [] as (() => void)[], holdNext: false }
  const fetchMock = vi.fn(async (url: string, options: RequestInit = {}) => {
    if (url.endsWith('/api/auth/refresh')) {
      server.refreshes++
      await new Promise((resolve) => setTimeout(resolve, 5))
      return canRefresh && server.refreshes === 1 ? json(200, { token: 'new' }) : json(401)
    }
    const sent = new Headers(options.headers).get('Authorization')
    if (server.holdNext) {
      server.holdNext = false
      await new Promise<void>((resolve) => server.held.push(resolve))
    }
    return json(sent === `Bearer ${server.valid}` ? 200 : 401)
  })
  vi.stubGlobal('fetch', fetchMock)
  return server
}

describe('expired access token', () => {
  const onFailure = vi.fn()
  let stored: Record<string, string>
  let auth: ReturnType<typeof useAuthStore>

  beforeEach(() => {
    stored = { token: 'old' }
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored[key] ?? null,
      setItem: (key: string, value: string) => { stored[key] = value },
      removeItem: (key: string) => { delete stored[key] },
    })
    setActivePinia(createPinia())
    auth = useAuthStore()
    onFailure.mockReset()
    setOnAuthFailure(onFailure)
  })
  afterEach(() => vi.unstubAllGlobals())

  const statuses = async (n: number) =>
    (await Promise.all(Array.from({ length: n }, (_, i) => get(`/api/${i}`)))).map((r) => r.status)

  it('is refreshed once for parallel requests, which are all sent again', async () => {
    const server = makeServer()
    expect(await statuses(6)).toEqual([200, 200, 200, 200, 200, 200])
    expect(server.refreshes).toBe(1)
    expect(auth.token).toBe('new')
    expect(stored.token).toBe('new')
    expect(onFailure).not.toHaveBeenCalled()
  })

  it('is not refreshed again for a 401 that arrives after the refresh', async () => {
    const server = makeServer()
    server.holdNext = true
    const late = get('/api/late')
    expect((await get('/api/first')).status).toBe(200)
    server.held[0]!()
    expect((await late).status).toBe(200)
    expect(server.refreshes).toBe(1)
    expect(onFailure).not.toHaveBeenCalled()
  })

  it('can be refreshed again later', async () => {
    const server = makeServer()
    await get('/api/a')
    server.valid = 'newer'
    server.refreshes = 0
    expect((await get('/api/b')).status).toBe(401)
    expect(server.refreshes).toBe(1)
  })

  it('signs out once when the refresh is refused', async () => {
    const server = makeServer({ canRefresh: false })
    expect(await statuses(4)).toEqual([401, 401, 401, 401])
    expect(server.refreshes).toBe(1)
    expect(auth.token).toBeNull()
    expect(onFailure).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['gets no answer', () => Promise.reject(new TypeError('offline')), 'offline'],
    ...[429, 500, 502, 503].map((status) => [
      `fails with ${status}`,
      () => Promise.resolve(json(status)),
      `Your session could not be renewed (Error ${status}). Try again.`,
    ] as const),
  ] as const)('stays signed in when the refresh request %s', async (_, refresh, message) => {
    vi.stubGlobal('fetch', vi.fn((url: string) =>
      url.endsWith('/refresh') ? refresh() : Promise.resolve(json(401)),
    ))
    const results = await Promise.allSettled([get('/api/a'), get('/api/b')])
    expect(results.map((r) => r.status === 'rejected' && r.reason.message)).toEqual([message, message])
    expect(auth.token).toBe('old')
    expect(stored.token).toBe('old')
    expect(onFailure).not.toHaveBeenCalled()
    // The next request tries again.
    makeServer()
    expect((await get('/api/a')).status).toBe(200)
  })

  it('stays signed out when that happens during a refresh', async () => {
    makeServer()
    const pending = get('/api/a')
    await new Promise((resolve) => setTimeout(resolve))
    auth.logout()
    expect((await pending).status).toBe(401)
    expect(auth.token).toBeNull()
  })

  describe('with another tab', () => {
    /** Runs `before` while this tab waits for the lock. */
    const lock = (before: () => void) =>
      vi.stubGlobal('navigator', { locks: { request: async (_: string, run: () => unknown) => { before(); return run() } } })

    it('takes over the token that tab got while this one waited', async () => {
      const server = makeServer()
      lock(() => { stored.token = 'new' })
      expect((await get('/api/a')).status).toBe(200)
      expect(server.refreshes).toBe(0)
      expect(auth.token).toBe('new')
    })

    it.each([true, false])('signs out when that tab already has (with locks: %s)', async (locks) => {
      const server = makeServer()
      if (locks) lock(() => {})
      else vi.stubGlobal('navigator', {})
      delete stored.token
      expect((await get('/api/a')).status).toBe(401)
      expect(server.refreshes).toBe(0)
      expect(stored.token).toBeUndefined()
      expect(onFailure).toHaveBeenCalledTimes(1)
    })

    it('signs out when that tab did while this one waited', async () => {
      const server = makeServer()
      lock(() => { delete stored.token })
      expect((await get('/api/a')).status).toBe(401)
      expect(server.refreshes).toBe(0)
      expect(onFailure).toHaveBeenCalledTimes(1)
    })
  })
})
