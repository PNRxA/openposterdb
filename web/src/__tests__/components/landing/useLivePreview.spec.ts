import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, ref, type EffectScope } from 'vue'
import { flushPromises } from '@vue/test-utils'
import { useLivePreview } from '@/components/landing/useLivePreview'

describe('useLivePreview', () => {
  let scope: EffectScope
  let answers: Record<string, (r: { ok: boolean; status: number; blob?: () => Promise<Blob> }) => void>
  const ok = (name: string) => ({ ok: true, status: 200, blob: () => Promise.resolve(new Blob([name], { type: name })) })

  beforeEach(() => {
    vi.useFakeTimers()
    scope = effectScope()
    answers = {}
    vi.stubGlobal('fetch', vi.fn((url: string) => new Promise((resolve) => { answers[url] = resolve })))
    vi.spyOn(URL, 'createObjectURL').mockImplementation((b) => `blob:${(b as Blob).type}`)
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})
  })
  afterEach(() => {
    scope.stop()
    vi.useRealTimers()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  function start(initial: string | null) {
    const url = ref(initial)
    return { url, preview: scope.run(() => useLivePreview(url, 400))! }
  }

  it('loads at once, then waits for changes to settle', async () => {
    const { url, preview } = start('/a')
    expect(fetch).toHaveBeenCalledTimes(1)
    answers['/a']!(ok('a'))
    await flushPromises()
    expect(preview.src.value).toBe('blob:a')

    url.value = '/b'
    await nextTick()
    vi.advanceTimersByTime(200)
    url.value = '/c'
    await nextTick()
    // The old picture is marked as out of date meanwhile.
    expect(preview.status.value).toBe('loading')
    vi.advanceTimersByTime(399)
    expect(fetch).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(1)
    expect(fetch).toHaveBeenCalledTimes(2)
    expect(answers['/b']).toBeUndefined()
  })

  it('ignores the answer to an earlier URL', async () => {
    const { url, preview } = start('/a')
    url.value = '/b'
    await nextTick()
    vi.advanceTimersByTime(400)
    answers['/b']!(ok('b'))
    await flushPromises()
    answers['/a']!(ok('a'))
    await flushPromises()
    expect(preview.src.value).toBe('blob:b')
    expect(preview.status.value).toBe('ready')
  })

  it('explains a missing image and drops the old one', async () => {
    const { url, preview } = start('/a')
    answers['/a']!(ok('a'))
    await flushPromises()
    url.value = '/b'
    await nextTick()
    vi.advanceTimersByTime(400)
    answers['/b']!({ ok: false, status: 404 })
    await flushPromises()
    expect(preview.src.value).toBe('')
    expect(preview.error.value).toContain('Not found')
    expect(preview.canRetry.value).toBe(false)
  })

  it('can try again after a server error', async () => {
    const { preview } = start('/a')
    answers['/a']!({ ok: false, status: 500 })
    await flushPromises()
    expect(preview.error.value).toContain('500')
    preview.retry()
    answers['/a']!(ok('a'))
    await flushPromises()
    expect(preview.status.value).toBe('ready')
  })

  it('requests nothing without a URL', () => {
    expect(start(null).preview.status.value).toBe('idle')
    expect(fetch).not.toHaveBeenCalled()
  })
})
