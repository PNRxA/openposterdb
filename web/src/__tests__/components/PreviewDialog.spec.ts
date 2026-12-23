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

  beforeEach(() => {
    URL.createObjectURL = vi.fn(() => 'blob:1')
    URL.revokeObjectURL = vi.fn()
  })

  function mountDialog(imageFn: () => Promise<unknown>) {
    return mount(PreviewDialog, {
      props: { kind: 'poster', target, open: true, imageFn: imageFn as () => Promise<Response> },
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
    const wrapper = mountDialog(() => Promise.resolve({ ok: false, status: 404 }))
    await flushPromises()
    expect(wrapper.get('[role="alert"]').text()).toBe('This poster is not stored on the server.')
  })
})
