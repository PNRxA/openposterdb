import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import PreviewDialog from '@/components/images/PreviewDialog.vue'

const stubs = {
  Dialog: { template: '<div v-if="open"><slot /></div>', props: ['open'] },
  DialogContent: { template: '<div><slot /></div>' },
  DialogHeader: { template: '<div><slot /></div>' },
  DialogTitle: { template: '<div><slot /></div>' },
}

describe('PreviewDialog', () => {
  const target = { key: 'imdb/tt1@i.zm' }
  const image = { ok: true, status: 200, blob: () => Promise.resolve(new Blob()) }

  const renderFn = vi.fn()

  beforeEach(() => {
    renderFn.mockReset()
    vi.stubGlobal('fetch', vi.fn())
    URL.createObjectURL = vi.fn(() => 'blob:1')
    URL.revokeObjectURL = vi.fn()
  })

  function mountDialog(imageFn: () => Promise<unknown>) {
    return mount(PreviewDialog, {
      props: { kind: 'poster', target, open: true, imageFn: imageFn as () => Promise<Response>, renderFn },
      global: { stubs },
    })
  }

  it('tries again when a failed preview is opened again', async () => {
    const imageFn = vi.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValue(image)
    const wrapper = mountDialog(imageFn)
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe('Failed to load poster')

    await wrapper.setProps({ open: false })
    await wrapper.setProps({ open: true })
    await flushPromises()
    expect(imageFn).toHaveBeenCalledTimes(2)
    expect(wrapper.get('img').attributes('src')).toBe('blob:1')
  })

  it('keeps an image it has when opened again', async () => {
    const imageFn = vi.fn().mockResolvedValue(image)
    const wrapper = mountDialog(imageFn)
    await flushPromises()
    await wrapper.setProps({ open: false })
    await wrapper.setProps({ open: true })
    await flushPromises()
    expect(imageFn).toHaveBeenCalledTimes(1)
  })

  it('says so when the file is empty or damaged, and tries again when opened again', async () => {
    const imageFn = vi.fn().mockResolvedValue(image)
    const wrapper = mountDialog(imageFn)
    await flushPromises()
    await wrapper.get('img').trigger('error')
    expect(wrapper.find('img').exists()).toBe(false)
    expect(wrapper.get('[role="alert"]').text()).toBe('This poster is not stored on the server.')

    await wrapper.setProps({ open: false })
    await wrapper.setProps({ open: true })
    await flushPromises()
    expect(imageFn).toHaveBeenCalledTimes(2)
    expect(wrapper.find('img').exists()).toBe(true)
  })

  it('tells a file that is not there from a failed request', async () => {
    const wrapper = mountDialog(() => Promise.resolve(new Response(null, { status: 404 })))
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe('This poster is not stored on the server.')
    expect(renderFn).not.toHaveBeenCalled()
    expect(fetch).not.toHaveBeenCalled()
  })

  describe('without image files on the server', () => {
    const CDN_URL = '/c/abc/imdb/poster-default/tt1'
    const external = (cdn_url: string | null = CDN_URL) =>
      Response.json({ error: 'not in memory', external_cache_only: true, cdn_url, created_at: 1000 }, { status: 404 })
    const picture = (headers = {}) => new Response('bytes', { headers: { 'Content-Type': 'image/jpeg', ...headers } })
    const deferred = () => {
      let resolve!: (res: Response) => void
      const promise = new Promise<Response>((r) => (resolve = r))
      return { promise, resolve }
    }

    it("shows the CDN's copy", async () => {
      const cdn = deferred()
      vi.mocked(fetch).mockReturnValue(cdn.promise)
      const wrapper = mountDialog(async () => external())
      await flushPromises()
      expect(wrapper.get('[role="status"]').text()).toBe('Loading the copy from the CDN.')

      cdn.resolve(picture())
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
      expect(wrapper.get('[role="status"]').text()).toBe('')
      expect(renderFn).not.toHaveBeenCalled()
    })

    it('says that the server is at work, then what is shown', async () => {
      const render = deferred()
      renderFn.mockReturnValue(render.promise)
      const wrapper = mountDialog(async () => external(null))
      await flushPromises()
      expect(fetch).not.toHaveBeenCalled()
      const status = wrapper.get('[role="status"]')
      expect(status.text()).toBe('The server is making this poster again. This can take several seconds.')

      render.resolve(picture({ 'X-Image-Match': 'exact' }))
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
      // The same element, or screen readers would miss the change.
      expect(wrapper.get('[role="status"]').element).toBe(status.element)
      expect(status.text()).toBe('Made again just now. Ratings or artwork can differ from the copy users get.')
    })

    it('has the image made again when the copy of the CDN is damaged', async () => {
      vi.mocked(fetch).mockResolvedValue(picture())
      renderFn.mockResolvedValue(picture({ 'X-Image-Match': 'exact' }))
      const wrapper = mountDialog(async () => external())
      await flushPromises()
      await wrapper.get('img').trigger('error')
      await flushPromises()
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(wrapper.get('[role="status"]').text()).toContain('Made again just now.')

      // That one can be damaged too, which must not start over.
      await wrapper.get('img').trigger('error')
      await flushPromises()
      expect(renderFn).toHaveBeenCalledTimes(1)
      expect(wrapper.get('[role="alert"]').text()).toBe('Failed to load poster')
      expect(wrapper.get('[role="status"]').text()).toBe('')
    })

    it("shows the server's message, and tries again when opened again", async () => {
      renderFn.mockResolvedValueOnce(Response.json({ error: 'It is from an older version.' }, { status: 400 }))
      const wrapper = mountDialog(async () => external(null))
      await flushPromises()
      expect(wrapper.get('[role="alert"]').text()).toBe('It is from an older version.')

      renderFn.mockResolvedValue(picture())
      await wrapper.setProps({ open: false })
      await wrapper.setProps({ open: true })
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
    })

    it('stops after the current step when closed, and starts again when reopened', async () => {
      const cdn = deferred()
      vi.mocked(fetch).mockReturnValue(cdn.promise)
      const imageFn = vi.fn(async () => external())
      const wrapper = mountDialog(imageFn)
      await flushPromises()
      await wrapper.setProps({ open: false })
      cdn.resolve(new Response(null, { status: 404 }))
      await flushPromises()
      expect(renderFn).not.toHaveBeenCalled()

      imageFn.mockResolvedValue(picture())
      await wrapper.setProps({ open: true })
      await flushPromises()
      expect(imageFn).toHaveBeenCalledTimes(2)
      expect(wrapper.find('img').exists()).toBe(true)
    })

    it('drops a load from the CDN that hangs when closed, and starts again when reopened', async () => {
      vi.mocked(fetch).mockReturnValue(new Promise(() => {}))
      const imageFn = vi.fn(async () => external())
      const wrapper = mountDialog(imageFn)
      await flushPromises()
      await wrapper.setProps({ open: false })
      expect(vi.mocked(fetch).mock.calls[0]![1]!.signal!.aborted).toBe(true)

      vi.mocked(fetch).mockResolvedValue(picture())
      await wrapper.setProps({ open: true })
      await flushPromises()
      expect(imageFn).toHaveBeenCalledTimes(2)
      expect(wrapper.find('img').exists()).toBe(true)
      expect(renderFn).not.toHaveBeenCalled()
    })

    it('keeps an image that was made while the dialog was closed', async () => {
      const render = deferred()
      renderFn.mockReturnValue(render.promise)
      const wrapper = mountDialog(async () => external(null))
      await flushPromises()
      await wrapper.setProps({ open: false })
      render.resolve(picture())
      await flushPromises()
      await wrapper.setProps({ open: true })
      await flushPromises()
      expect(wrapper.find('img').exists()).toBe(true)
      expect(renderFn).toHaveBeenCalledTimes(1)
    })

    it('drops every step of an earlier image', async () => {
      const cdn = deferred()
      vi.mocked(fetch).mockReturnValue(cdn.promise)
      const imageFn = vi.fn().mockResolvedValueOnce(external()).mockResolvedValue(picture())
      const wrapper = mountDialog(imageFn)
      await flushPromises()
      await wrapper.setProps({ target: { key: 'imdb/tt2@i.zm' } })
      cdn.resolve(new Response(null, { status: 404 }))
      await flushPromises()
      expect(imageFn).toHaveBeenLastCalledWith('imdb/tt2%40i.zm')
      expect(renderFn).not.toHaveBeenCalled()
      expect(URL.createObjectURL).toHaveBeenCalledTimes(1)
      expect(wrapper.get('[role="status"]').text()).toBe('')
    })
  })
})
