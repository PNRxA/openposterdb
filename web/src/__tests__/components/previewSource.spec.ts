import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The real helper runs, next to a signed-in user whose token must stay out of it.
vi.mock('@/stores/auth', () => ({ useAuthStore: () => ({ token: 'secret' }) }))

import { isOlderThanRow, loadPreview, renderPreview, type PreviewStep } from '@/components/images/previewSource'

const CREATED = 1_700_000_000
const CDN_URL = '/c/0123/imdb/poster-default/tt1.jpg'
const http = (epoch: number) => new Date(epoch * 1000).toUTCString()

const EXACT = 'Made again just now. Ratings can differ from the copy users get.'
const CHANGED =
  'The ratings or artwork have changed since this image was made, so this one can look different from the copy users get.'
const CDN_IS_OLD = 'The CDN still has the copy from before the purge.'

const picture = (headers: Record<string, string> = {}) =>
  new Response('bytes', { headers: { 'Content-Type': 'image/jpeg', ...headers } })
const external = (extra = {}, headers = {}) =>
  Response.json(
    { error: 'not in memory', external_cache_only: true, cdn_url: CDN_URL, created_at: CREATED, ...extra },
    { status: 404, headers },
  )

describe('loadPreview', () => {
  const imageFn = vi.fn()
  const renderFn = vi.fn()
  const cdn = vi.fn()
  let steps: PreviewStep[]
  /** Nobody waits any more once this step would begin. */
  let stopAt: PreviewStep | null

  beforeEach(() => {
    vi.resetAllMocks()
    vi.stubGlobal('fetch', cdn)
    steps = []
    stopAt = null
    imageFn.mockResolvedValue(external())
    renderFn.mockImplementation(async () => picture({ 'X-Image-Match': 'exact' }))
  })

  const source = () => ({
    kind: 'poster' as const,
    key: 'imdb/tt1@i.zm',
    imageFn,
    renderFn,
    signal: new AbortController().signal,
    begin(step: PreviewStep) {
      if (step === stopAt) return false
      steps.push(step)
      return true
    },
  })
  const load = () => loadPreview(source())

  it('takes the image from the server when it has it', async () => {
    imageFn.mockResolvedValue(picture())
    expect(await load()).toMatchObject({ from: 'server', blob: expect.anything() })
    expect(imageFn).toHaveBeenCalledWith('imdb/tt1%40i.zm')
    expect(steps).toEqual([])
    expect(cdn).not.toHaveBeenCalled()
  })

  it.each([
    ['a plain 404', () => new Response(null, { status: 404 }), 'This poster is not stored on the server.'],
    ['a 404 of a server with files', () => Response.json({ error: 'not found' }, { status: 404 }), 'This poster is not stored on the server.'],
    ['a server error', () => Response.json({ external_cache_only: true }, { status: 500 }), 'Failed to load poster'],
  ])('stops at %s', async (_, res, problem) => {
    imageFn.mockResolvedValue(res())
    expect(await load()).toEqual({ problem })
    expect(steps).toEqual([])
  })

  it('stops when the server cannot be reached', async () => {
    imageFn.mockRejectedValue(new TypeError('offline'))
    expect(await load()).toEqual({ problem: 'Failed to load poster' })
  })

  it("takes the CDN's copy, without the admin's login", async () => {
    cdn.mockResolvedValue(picture({ Date: http(CREATED + 900), Age: '890' }))
    const result = await load()
    expect(result).toMatchObject({ from: 'cdn' })
    expect(result).not.toHaveProperty('note')
    expect(cdn.mock.calls).toEqual([[CDN_URL, { cache: 'no-store', credentials: 'omit', signal: expect.any(AbortSignal) }]])
    expect(steps).toEqual(['cdn'])
    expect(renderFn).not.toHaveBeenCalled()
  })

  it.each([
    ['exact', EXACT],
    ['changed', CHANGED],
  ])('makes the image again when the copy is older than the row (%s)', async (match, note) => {
    cdn.mockResolvedValue(picture({ Date: http(CREATED + 900), Age: '1000' }))
    renderFn.mockResolvedValue(picture({ 'X-Image-Match': match }))
    expect(await load()).toMatchObject({ from: 'render', note: `${note} ${CDN_IS_OLD}` })
    expect(steps).toEqual(['cdn', 'render'])
  })

  it.each([
    ['has an error', () => new Response(null, { status: 404, headers: { 'Content-Type': 'image/png' } })],
    ['has a page', () => new Response('<html>', { headers: { 'Content-Type': 'text/html' } })],
    ['has no type', () => new Response(new Uint8Array([1]))],
    ['breaks off', () => Object.assign(picture(), { blob: () => Promise.reject(new TypeError('aborted')) })],
  ])('makes the image again when the CDN %s', async (_, res) => {
    cdn.mockResolvedValue(res())
    expect(await load()).toMatchObject({ from: 'render', note: EXACT })
    expect(renderFn).toHaveBeenCalledWith('imdb/tt1%40i.zm')
  })

  it('makes the image again when the CDN cannot be reached', async () => {
    cdn.mockRejectedValue(new TypeError('Failed to fetch'))
    expect(await load()).toMatchObject({ from: 'render', note: EXACT })
  })

  describe('when the CDN does not finish', () => {
    beforeEach(() => void vi.useFakeTimers())
    afterEach(() => void vi.useRealTimers())

    const untilAborted = (signal: AbortSignal) =>
      new Promise<never>((_, reject) => signal.addEventListener('abort', () => reject(new Error('aborted'))))

    it.each([
      ['sends nothing', (signal: AbortSignal) => untilAborted(signal)],
      ['stalls halfway', async (signal: AbortSignal) => Object.assign(picture(), { blob: () => untilAborted(signal) })],
    ])('makes the image again when it %s', async (_, answer) => {
      cdn.mockImplementation((_url, options) => answer(options?.signal ?? new AbortController().signal))
      const done = vi.fn()
      load().then(done)
      await vi.advanceTimersByTimeAsync(14_900)
      expect(steps).toEqual(['cdn'])
      await vi.advanceTimersByTimeAsync(200)
      expect(done).toHaveBeenCalledWith(expect.objectContaining({ from: 'render', note: EXACT }))
      expect(vi.getTimerCount()).toBe(0)
    })
  })

  it.each([500, 502, 503])('explains that the server could not make the image (%s)', async (status) => {
    renderFn.mockResolvedValue(Response.json({ error: 'Internal server error' }, { status }))
    expect(await renderPreview({ ...source(), kind: 'logo' })).toEqual({
      problem: 'The server could not make this logo. TMDB or a rating service may be unavailable. Try again later.',
    })
  })

  it('makes the image again when it has no recorded address', async () => {
    imageFn.mockResolvedValue(external({ cdn_url: null }))
    renderFn.mockResolvedValue(picture({ 'X-Image-Match': 'changed' }))
    expect(await load()).toMatchObject({ from: 'render', note: CHANGED })
    expect(cdn).not.toHaveBeenCalled()
    expect(steps).toEqual(['render'])
  })

  it("passes on the server's message when it can't make the image", async () => {
    imageFn.mockResolvedValue(external({ cdn_url: null }))
    renderFn.mockResolvedValue(Response.json({ error: 'Its key does not record all settings.' }, { status: 400 }))
    expect(await load()).toEqual({ problem: 'Its key does not record all settings.' })
    renderFn.mockRejectedValue(new TypeError('offline'))
    expect(await renderPreview(source())).toEqual({ problem: 'Failed to load poster' })
  })

  it.each(['cdn', 'render'] as const)('does not begin with %s when nobody waits any more', async (step) => {
    cdn.mockResolvedValue(new Response(null, { status: 404 }))
    stopAt = step
    expect(await load()).toBeNull()
    expect(cdn).toHaveBeenCalledTimes(step === 'cdn' ? 0 : 1)
    expect(renderFn).not.toHaveBeenCalled()
  })
})

describe('isOlderThanRow', () => {
  const now = CREATED + 86_400
  const check = (headers: Record<string, string>, serverDate: string | null = http(now)) =>
    isOlderThanRow(new Headers(headers), CREATED, serverDate)

  it.each([
    ['made for the row', { Date: http(now), Age: '86400' }, false],
    ['a few seconds apart', { Date: http(now), Age: '86405' }, false],
    ['made before the row', { Date: http(now), Age: '86406' }, true],
    ['just made, without an Age', { Date: http(now) }, false],
    ['an old Date without an Age', { Date: http(CREATED - 60) }, true],
    ['an Age that is no number', { Date: http(now), Age: 'x' }, false],
    ['no Date', { Age: '999999' }, false],
    ['neither', {}, false],
    // These CDNs would count the age twice otherwise.
    ['the Date of the original answer, made for the row', { Date: http(CREATED), Age: '86400' }, false],
    ['the Date of the original answer, made before the row', { Date: http(CREATED - 60), Age: '86460' }, true],
  ])('%s', (_, headers, expected) => {
    expect(check(headers)).toBe(expected)
  })

  it("works without the server's own Date", () => {
    expect(check({ Date: http(now), Age: '86406' }, null)).toBe(true)
    expect(check({ Date: http(now), Age: '86400' }, null)).toBe(false)
  })

  it('cannot tell without a row time', () => {
    expect(isOlderThanRow(new Headers({ Date: http(1) }), null, null)).toBe(false)
  })
})
