import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import ImageThumb from '@/components/images/ImageThumb.vue'
import { THUMB_CONCURRENCY } from '@/components/images/thumbQueue'

const image = () => ({ ok: true, blob: () => Promise.resolve(new Blob()) }) as Response
const props = { kind: 'poster', cacheKey: 'imdb/tt1@i', version: 1 } as const

describe('ImageThumb', () => {
  let n = 0
  beforeEach(() => {
    n = 0
    URL.createObjectURL = vi.fn(() => `blob:${++n}`)
    URL.revokeObjectURL = vi.fn()
  })
  afterEach(() => vi.unstubAllGlobals())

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
  })

  it('waits until it is near the viewport', async () => {
    let notify!: (entries: { isIntersecting: boolean }[]) => void
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(callback: typeof notify) {
          notify = callback
        }
        observe() {}
        disconnect() {}
      },
    )
    const load = vi.fn().mockResolvedValue(image())
    mount(ImageThumb, { props: { ...props, load } })
    await flushPromises()
    expect(load).not.toHaveBeenCalled()
    notify([{ isIntersecting: true }])
    await flushPromises()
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
})
