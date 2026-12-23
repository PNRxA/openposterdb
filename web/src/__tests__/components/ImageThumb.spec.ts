import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ImageThumb from '@/components/images/ImageThumb.vue'
import { FULL_IMAGE_CONCURRENCY, THUMB_CONCURRENCY } from '@/components/images/thumbQueue'

const image = () => ({ ok: true, blob: () => Promise.resolve(new Blob()) }) as Response
const imageFn = vi.fn()
const renderFn = vi.fn()
const props = { kind: 'poster', cacheKey: 'imdb/tt1@i', version: 1, imageFn, renderFn } as const

describe('ImageThumb', () => {
  let n = 0
  beforeEach(() => {
    n = 0
    imageFn.mockReset()
    renderFn.mockReset()
    URL.createObjectURL = vi.fn(() => `blob:${++n}`)
    URL.revokeObjectURL = vi.fn()
  })
  afterEach(() => vi.unstubAllGlobals())

  /** Returns a function that reports whether thumbnails came into view or left, all entries at once. */
  function stubObserver() {
    const callbacks = new Map<Element, (entries: { isIntersecting: boolean }[]) => void>()
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
        observe(element: Element) {
          callbacks.set(element, this.callback)
        }
        disconnect() {}
      },
    )
    return async (wrapper: { element: Element }, ...inView: boolean[]) => {
      // It is observed a tick after it was mounted.
      await flushPromises()
      callbacks.get(wrapper.element)!(inView.map((isIntersecting) => ({ isIntersecting })))
      await flushPromises()
    }
  }

  it('shows the image and revokes its URL when removed', async () => {
    const load = vi.fn().mockResolvedValue(image())
    const wrapper = mount(ImageThumb, { props: { ...props, load } })
    await flushPromises()
    expect(load).toHaveBeenCalledWith('imdb/tt1%40i')
    expect(wrapper.get('img').attributes('src')).toBe('blob:1')
    wrapper.unmount()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1')
  })

  it('loads again when the same key gets new bytes', async () => {
    const load = vi.fn().mockResolvedValue(image())
    const wrapper = mount(ImageThumb, { props: { ...props, load } })
    await flushPromises()
    await wrapper.setProps({ version: 2 })
    await flushPromises()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1')
    expect(wrapper.get('img').attributes('src')).toBe('blob:2')
  })

  it.each([
    ['a missing file', () => Promise.resolve({ ok: false, status: 404 } as Response)],
    ['a network error', () => Promise.reject(new Error('offline'))],
  ])('shows a placeholder for %s', async (_, load) => {
    const wrapper = mount(ImageThumb, { props: { ...props, load } })
    await flushPromises()
    expect(wrapper.find('img').exists()).toBe(false)
    expect(wrapper.find('[data-testid="thumb-missing"]').exists()).toBe(true)
    // This server has files, so it is not asked to make the image again.
    expect(imageFn).not.toHaveBeenCalled()
    expect(renderFn).not.toHaveBeenCalled()
  })

  it('waits until it is near the viewport', async () => {
    const scroll = stubObserver()
    const load = vi.fn().mockResolvedValue(image())
    const wrapper = mount(ImageThumb, { props: { ...props, load } })
    await flushPromises()
    expect(load).not.toHaveBeenCalled()
    // Only the latest entry counts.
    await scroll(wrapper, true, false)
    expect(load).not.toHaveBeenCalled()
    await scroll(wrapper, false, true)
    expect(load).toHaveBeenCalledTimes(1)
  })

  it('limits parallel requests and drops queued ones on unmount', async () => {
    const finish: (() => void)[] = []
    const load = vi.fn(() => new Promise<Response>((resolve) => finish.push(() => resolve(image()))))
    const wrappers = Array.from({ length: THUMB_CONCURRENCY + 2 }, () => mount(ImageThumb, { props: { ...props, load } }))
    expect(load).toHaveBeenCalledTimes(THUMB_CONCURRENCY)

    wrappers[THUMB_CONCURRENCY]!.unmount()
    finish.splice(0).forEach((done) => done())
    await flushPromises()
    expect(load).toHaveBeenCalledTimes(THUMB_CONCURRENCY + 1)
    finish.forEach((done) => done())
    await flushPromises()
  })

  it('shows that it is loading, until it has the image or none', async () => {
    const LOADING = '[data-testid="thumb-loading"]'
    let answer!: (res: Response) => void
    const load = vi.fn(() => new Promise<Response>((resolve) => (answer = resolve)))
    const wrapper = mount(ImageThumb, { props: { ...props, kind: 'logo', load } })
    expect(wrapper.get(LOADING).element.tagName).toBe('SPAN')
    expect(wrapper.get(LOADING).attributes('aria-hidden')).toBe('true')
    answer(image())
    await flushPromises()
    expect(wrapper.find(LOADING).exists()).toBe(false)

    await wrapper.setProps({ cacheKey: 'imdb/tt2@i' })
    expect(wrapper.find(LOADING).exists()).toBe(true)
    answer({ ok: false, status: 500 } as Response)
    await flushPromises()
    expect(wrapper.find(LOADING).exists()).toBe(false)
    expect(wrapper.find('[data-testid="thumb-missing"]').exists()).toBe(true)
  })

  it('keeps the old image while a newer one loads, but not that of another key', async () => {
    let answer!: (res: Response) => void
    const load = vi.fn(() => new Promise<Response>((resolve) => (answer = resolve)))
    const wrapper = mount(ImageThumb, { props: { ...props, load } })
    answer(image())
    await flushPromises()
    await wrapper.setProps({ version: 2 })
    expect(wrapper.get('img').attributes('src')).toBe('blob:1')
    expect(URL.revokeObjectURL).not.toHaveBeenCalled()
    answer(image())
    await flushPromises()
    expect(wrapper.get('img').attributes('src')).toBe('blob:2')
    expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:1']])

    await wrapper.setProps({ cacheKey: 'imdb/tt2@i' })
    expect(wrapper.find('img').exists()).toBe(false)
    expect(URL.revokeObjectURL).toHaveBeenLastCalledWith('blob:2')
  })

  it('keeps the old image when a newer one fails, and tries again after the next fetch of the list', async () => {
    const load = vi.fn().mockResolvedValueOnce(image()).mockResolvedValueOnce({ ok: false, status: 500 }).mockResolvedValue(image())
    const wrapper = mount(ImageThumb, { props: { ...props, load, listedAt: 1 } })
    await flushPromises()
    await wrapper.setProps({ version: 2 })
    await flushPromises()
    expect(wrapper.get('img').attributes('src')).toBe('blob:1')
    await wrapper.setProps({ listedAt: 2 })
    await flushPromises()
    expect(wrapper.get('img').attributes('src')).toBe('blob:2')
  })

  it('tries a failed image again once per fetch of the list, and only that', async () => {
    const load = vi.fn().mockResolvedValue({ ok: false, status: 500 })
    const wrapper = mount(ImageThumb, { props: { ...props, load, listedAt: 1 } })
    await flushPromises()
    // Another list is on its way.
    await wrapper.setProps({ listedAt: 0 })
    await flushPromises()
    expect(load).toHaveBeenCalledTimes(1)
    await wrapper.setProps({ listedAt: 2 })
    await flushPromises()
    expect(load).toHaveBeenCalledTimes(2)

    let answer!: (res: Response) => void
    load.mockReturnValue(new Promise<Response>((resolve) => (answer = resolve)))
    await wrapper.setProps({ listedAt: 3 })
    await wrapper.setProps({ listedAt: 4 })
    expect(load).toHaveBeenCalledTimes(3)
    answer(image())
    await flushPromises()
    await wrapper.setProps({ listedAt: 5 })
    await flushPromises()
    expect(load).toHaveBeenCalledTimes(3)
    expect(wrapper.find('img').exists()).toBe(true)
  })

  it('tries a failed image that is out of view again when it is back', async () => {
    const scroll = stubObserver()
    const load = vi.fn().mockResolvedValueOnce({ ok: false, status: 500 }).mockResolvedValue(image())
    const wrapper = mount(ImageThumb, { props: { ...props, load, listedAt: 1 } })
    await scroll(wrapper, true)
    await scroll(wrapper, false)
    await scroll(wrapper, true)
    await scroll(wrapper, false)
    await wrapper.setProps({ listedAt: 2 })
    await flushPromises()
    expect(load).toHaveBeenCalledTimes(1)
    await scroll(wrapper, true)
    expect(load).toHaveBeenCalledTimes(2)
    expect(wrapper.find('img').exists()).toBe(true)
  })

  describe('without image files on the server', () => {
    const MISSING = '[data-testid="thumb-missing"]'
    const CDN_URL = '/c/0123/imdb/poster-default/tt1.jpg'
    const gone = (cdn_url: string | null = null) =>
      Response.json({ external_cache_only: true, cdn_url, created_at: null }, { status: 404 })
    const picture = () => new Response('bytes', { headers: { 'Content-Type': 'image/jpeg' } })
    /** An answer that comes when told to. */
    function pending() {
      let answer!: (res: Response) => void
      const promise = new Promise<Response>((resolve) => (answer = resolve))
      return { promise, answer }
    }

    const load = vi.fn()
    const cdn = vi.fn()
    beforeEach(() => {
      load.mockReset().mockImplementation(async () => image())
      cdn.mockReset()
      vi.stubGlobal('fetch', cdn)
      imageFn.mockImplementation(async () => gone())
      renderFn.mockImplementation(async () => picture())
    })
    const mountThumb = (extra = {}) => mount(ImageThumb, { props: { ...props, load, inMemory: false, ...extra } })

    it("shows the server's full image if it has it after all", async () => {
      imageFn.mockResolvedValue(picture())
      const wrapper = mountThumb()
      await flushPromises()
      expect(load).not.toHaveBeenCalled()
      expect(imageFn).toHaveBeenCalledWith('imdb/tt1%40i')
      expect(wrapper.get('img').attributes('src')).toBe('blob:1')
      expect(renderFn).not.toHaveBeenCalled()
      wrapper.unmount()
      expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1')
    })

    it('shows the copy of the CDN', async () => {
      imageFn.mockResolvedValue(gone(CDN_URL))
      cdn.mockResolvedValue(picture())
      const wrapper = mountThumb()
      await flushPromises()
      expect(cdn).toHaveBeenCalledWith(CDN_URL, expect.anything())
      expect(wrapper.find('img').exists()).toBe(true)
      expect(renderFn).not.toHaveBeenCalled()
    })

    it('has the server make the image again when the CDN has none', async () => {
      imageFn.mockResolvedValue(gone(CDN_URL))
      cdn.mockResolvedValue(new Response(null, { status: 404 }))
      const wrapper = mountThumb()
      await flushPromises()
      expect(renderFn).toHaveBeenCalledWith('imdb/tt1%40i')
      expect(wrapper.find('img').exists()).toBe(true)
    })

    it('has the server make the image again when the copy of the CDN is damaged', async () => {
      imageFn.mockResolvedValue(gone(CDN_URL))
      cdn.mockResolvedValue(picture())
      const wrapper = mountThumb()
      await flushPromises()
      await wrapper.get('img').trigger('error')
      await flushPromises()
      expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1')
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(wrapper.get('img').attributes('src')).toBe('blob:2')

      await wrapper.get('img').trigger('error')
      await flushPromises()
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(wrapper.find(MISSING).exists()).toBe(true)
    })

    it('shows a placeholder when nothing has worked', async () => {
      renderFn.mockResolvedValue(Response.json({ error: 'too old' }, { status: 400 }))
      const wrapper = mountThumb()
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(false)
      expect(wrapper.find(MISSING).exists()).toBe(true)
    })

    it('goes on the same way when the image has left the memory since', async () => {
      load.mockResolvedValue({ ok: false, status: 404 })
      const wrapper = mountThumb({ inMemory: true })
      await flushPromises()
      expect(load).toHaveBeenCalledTimes(1)
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(wrapper.find('img').exists()).toBe(true)
    })

    it('stops at other errors of the small thumbnail', async () => {
      load.mockResolvedValue({ ok: false, status: 500 })
      const wrapper = mountThumb({ inMemory: true })
      await flushPromises()
      expect(imageFn).not.toHaveBeenCalled()
      expect(wrapper.find(MISSING).exists()).toBe(true)
    })

    it('keeps an image when it enters or leaves the memory, but not when it changes', async () => {
      const wrapper = mountThumb()
      await flushPromises()
      expect(wrapper.get('img').attributes('src')).toBe('blob:1')
      await wrapper.setProps({ inMemory: true })
      await wrapper.setProps({ inMemory: false })
      await flushPromises()
      expect(wrapper.get('img').attributes('src')).toBe('blob:1')
      expect(load).not.toHaveBeenCalled()
      expect(renderFn).toHaveBeenCalledTimes(1)

      // New bytes under the same key: the old picture would be wrong.
      await wrapper.setProps({ version: 2 })
      await flushPromises()
      expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1')
      expect(wrapper.get('img').attributes('src')).toBe('blob:2')
    })

    it('does not start over when an image on its way is reported gone', async () => {
      const render = pending()
      renderFn.mockReturnValue(render.promise)
      load.mockResolvedValue({ ok: false, status: 404 })
      const wrapper = mountThumb({ inMemory: true })
      await flushPromises()
      await wrapper.setProps({ inMemory: false })
      await flushPromises()
      expect(renderFn).toHaveBeenCalledTimes(1)
      render.answer(picture())
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
    })

    it('takes the small thumbnail once the image is in memory, and ignores the late render', async () => {
      const render = pending()
      renderFn.mockReturnValue(render.promise)
      const wrapper = mountThumb()
      await flushPromises()
      await wrapper.setProps({ inMemory: true })
      await flushPromises()
      expect(load).toHaveBeenCalledTimes(1)
      render.answer(picture())
      await flushPromises()
      expect(wrapper.get('img').attributes('src')).toBe('blob:1')
      expect(URL.createObjectURL).toHaveBeenCalledTimes(1)
    })

    it.each([
      ['removed', (wrapper: ReturnType<typeof mountThumb>) => wrapper.unmount()],
      ['given another key', (wrapper: ReturnType<typeof mountThumb>) => wrapper.setProps({ cacheKey: 'imdb/tt2@i' })],
      ['given another version', (wrapper: ReturnType<typeof mountThumb>) => wrapper.setProps({ version: 2 })],
    ])('ends the load from the CDN, without a render, when %s', async (_, change) => {
      imageFn.mockResolvedValueOnce(gone(CDN_URL)).mockResolvedValue(picture())
      let signal!: AbortSignal
      cdn.mockImplementation((_url, init: RequestInit) => {
        signal = init.signal!
        return new Promise((_resolve, reject) => signal.addEventListener('abort', () => reject(new Error('aborted'))))
      })
      const wrapper = mountThumb()
      await flushPromises()
      expect(signal.aborted).toBe(false)
      await change(wrapper)
      await flushPromises()
      expect(signal.aborted).toBe(true)
      expect(renderFn).not.toHaveBeenCalled()
    })

    it('begins no further step, and drops the result, once removed', async () => {
      const server = pending()
      imageFn.mockReturnValueOnce(server.promise)
      const first = mountThumb()
      const render = pending()
      renderFn.mockReturnValueOnce(render.promise)
      const second = mountThumb()
      await flushPromises()
      expect(renderFn).toHaveBeenCalledTimes(1)

      first.unmount()
      second.unmount()
      server.answer(gone(CDN_URL))
      render.answer(picture())
      await flushPromises()
      expect(cdn).not.toHaveBeenCalled()
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(URL.createObjectURL).not.toHaveBeenCalled()
    })

    it('makes few images at once, without holding up those in memory', async () => {
      const renders = Array.from({ length: FULL_IMAGE_CONCURRENCY + 2 }, pending)
      let next = 0
      renderFn.mockImplementation(() => renders[next++]!.promise)
      const wrappers = renders.map(() => mountThumb())
      await flushPromises()
      expect(imageFn).toHaveBeenCalledTimes(FULL_IMAGE_CONCURRENCY)
      expect(renderFn).toHaveBeenCalledTimes(FULL_IMAGE_CONCURRENCY)

      const quick = mountThumb({ inMemory: true })
      await flushPromises()
      expect(quick.find('img').exists()).toBe(true)

      // One that is still waiting never starts once it is gone.
      wrappers[FULL_IMAGE_CONCURRENCY]!.unmount()
      renders.forEach(({ answer }) => answer(picture()))
      await flushPromises()
      expect(imageFn).toHaveBeenCalledTimes(FULL_IMAGE_CONCURRENCY + 1)
      expect(wrappers[FULL_IMAGE_CONCURRENCY + 1]!.find('img').exists()).toBe(true)
    })

    /** Takes all places in the queue. The returned function ends that. */
    async function fillQueue() {
      const renders = Array.from({ length: FULL_IMAGE_CONCURRENCY }, pending)
      renders.forEach(({ promise }) => renderFn.mockReturnValueOnce(promise))
      const wrappers = renders.map((_, i) => mountThumb({ cacheKey: `imdb/busy${i}@i` }))
      await flushPromises()
      const free = async () => {
        renders.forEach(({ answer }) => answer(picture()))
        await flushPromises()
      }
      return { wrappers, free }
    }
    const rendered = () => renderFn.mock.calls.map(([key]) => key as string).filter((key) => !key.includes('busy'))

    it('leaves out images that were scrolled past, until they are in view again', async () => {
      const { free } = await fillQueue()
      const scroll = stubObserver()
      const passed = mountThumb({ cacheKey: 'imdb/passed@i' })
      const seen = mountThumb({ cacheKey: 'imdb/seen@i' })
      await scroll(passed, true)
      await scroll(seen, true)
      await scroll(passed, false)
      await free()
      expect(rendered()).toEqual(['imdb/seen%40i'])

      await scroll(passed, true)
      expect(rendered()).toEqual(['imdb/seen%40i', 'imdb/passed%40i'])
      expect(passed.find('img').exists()).toBe(true)
    })

    it('finishes a load that has begun when it is scrolled past', async () => {
      const scroll = stubObserver()
      const render = pending()
      renderFn.mockReturnValue(render.promise)
      const wrapper = mountThumb()
      await scroll(wrapper, true)
      await scroll(wrapper, false)
      render.answer(picture())
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
      await scroll(wrapper, true)
      expect(renderFn).toHaveBeenCalledTimes(1)
    })

    it('does not go on to the full image while it is out of view', async () => {
      const scroll = stubObserver()
      const small = pending()
      load.mockReturnValue(small.promise)
      const wrapper = mountThumb({ inMemory: true })
      await scroll(wrapper, true)
      await scroll(wrapper, false)
      small.answer(new Response(null, { status: 404 }))
      await flushPromises()
      expect(imageFn).not.toHaveBeenCalled()
      await scroll(wrapper, true)
      expect(wrapper.find('img').exists()).toBe(true)
      expect(load).toHaveBeenCalledTimes(1)
    })

    it('keeps the old image until the newer one is there, also when scrolled past meanwhile', async () => {
      const scroll = stubObserver()
      const wrapper = mountThumb()
      await scroll(wrapper, true)
      const { wrappers, free } = await fillQueue()
      for (const busy of wrappers) await scroll(busy, true)

      await wrapper.setProps({ version: 2 })
      await scroll(wrapper, false)
      // It is shown, but an older one: the flag alone must not end the wait.
      await wrapper.setProps({ inMemory: true })
      await wrapper.setProps({ inMemory: false })
      await free()
      expect(wrapper.get('img').attributes('src')).toBe('blob:1')
      expect(URL.revokeObjectURL).not.toHaveBeenCalled()
      expect(rendered()).toHaveLength(1)

      await scroll(wrapper, true)
      expect(rendered()).toHaveLength(2)
      expect(wrapper.get('img').attributes('src')).not.toBe('blob:1')
      expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:1']])
    })
  })
})
