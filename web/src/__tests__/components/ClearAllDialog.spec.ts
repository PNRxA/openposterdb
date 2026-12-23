import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import ClearAllDialog from '@/components/images/ClearAllDialog.vue'

const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')
const buttons = () => [...dialog()!.querySelectorAll('button')].map((b) => b.textContent!.trim())

const CLOSE_REQUESTS: [string, () => void][] = [
  ['Escape', () => dialog()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))],
  ['a click outside', () => document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }))],
]

describe('ClearAllDialog', () => {
  let wrapper: VueWrapper
  let finish: (res: unknown) => void
  let clearAllFn: ReturnType<typeof vi.fn<() => Promise<Response>>>

  beforeEach(async () => {
    clearAllFn = vi.fn(() => new Promise<Response>((resolve) => (finish = resolve as typeof finish)))
    wrapper = mount(ClearAllDialog, {
      props: { kind: 'poster', open: true, clearAllFn, 'onUpdate:open': (open: boolean) => wrapper.setProps({ open }) },
      global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] },
      attachTo: document.body,
    })
    await flushPromises()
    // Clicks outside only count from the next task on.
    await new Promise((resolve) => setTimeout(resolve))
  })
  afterEach(() => wrapper.unmount())

  async function confirm() {
    ;[...dialog()!.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Clear posters')!.click()
    await flushPromises()
  }

  it.each(CLOSE_REQUESTS)('closes on %s before it runs', async (_, requestClose) => {
    expect(buttons()).toEqual(['Cancel', 'Clear posters', 'Close'])
    requestClose()
    await flushPromises()
    expect(dialog()).toBeNull()
  })

  it.each(CLOSE_REQUESTS)('stays open on %s while it runs, so an error is not lost', async (_, requestClose) => {
    await confirm()
    requestClose()
    await flushPromises()
    expect(dialog()).not.toBeNull()

    finish({ ok: false, status: 500, json: () => Promise.resolve({ error: 'boom' }) })
    await flushPromises()
    expect(dialog()!.querySelector('[role="alert"]')!.textContent).toContain('boom')

    requestClose()
    await flushPromises()
    expect(dialog()).toBeNull()
  })

  it('keeps a focusable button while it runs, that does not start it again', async () => {
    await confirm()
    expect(dialog()!.querySelectorAll('button:not(:disabled)')).toHaveLength(1)
    await confirm()
    expect(clearAllFn).toHaveBeenCalledTimes(1)
  })

  it('has no close button while it runs, and closes once cleared', async () => {
    await confirm()
    expect(buttons()).toEqual(['Cancel', 'Clear posters'])

    finish({ ok: true, json: () => Promise.resolve({ meta_deleted: 2, external_cache_only: false }) })
    await flushPromises()
    expect(dialog()).toBeNull()
    expect(wrapper.emitted('cleared')).toEqual([['Cleared 2 cached posters.']])
  })

  it('says afterwards that the CDN keeps its copies, also without rows that tell', async () => {
    await confirm()
    finish({ ok: true, json: () => Promise.resolve({ meta_deleted: 2, external_cache_only: true }) })
    await flushPromises()
    expect(wrapper.emitted('cleared')).toEqual([
      ['Cleared 2 cached posters. The CDN keeps its old copies until they expire or are purged there.'],
    ])
  })
})
