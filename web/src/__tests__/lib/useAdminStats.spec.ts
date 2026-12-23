import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { defineComponent } from 'vue'
import { mount, flushPromises } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { ADMIN_STATS_KEY, useAdminStats } from '@/lib/useAdminStats'

const getStats = vi.hoisted(() => vi.fn())
vi.mock('@/lib/api', () => ({ adminApi: { getStats } }))

const Page = defineComponent({
  setup: () => ({ stats: useAdminStats().data }),
  template: '<p>{{ stats?.total_images }}</p>',
})

describe('useAdminStats', () => {
  let queryClient: QueryClient
  const open = async () => {
    const wrapper = mount(Page, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } })
    await flushPromises()
    return wrapper
  }

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    queryClient = new QueryClient()
    getStats.mockReset().mockResolvedValue({ ok: true, json: () => Promise.resolve({ total_images: 1 }) })
  })
  afterEach(() => {
    queryClient.clear()
    vi.useRealTimers()
  })

  it('does not count again when moving between pages or refocusing within 30 seconds', async () => {
    ;(await open()).unmount()
    vi.advanceTimersByTime(29_000)
    const wrapper = await open()
    window.dispatchEvent(new Event('visibilitychange'))
    await flushPromises()
    expect(getStats).toHaveBeenCalledTimes(1)
    wrapper.unmount()

    vi.advanceTimersByTime(2_000)
    await open()
    expect(getStats).toHaveBeenCalledTimes(2)
  })

  it('refetches at once when invalidated', async () => {
    const wrapper = await open()
    getStats.mockResolvedValue({ ok: true, json: () => Promise.resolve({ total_images: 2 }) })
    await queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY })
    await flushPromises()
    expect(wrapper.text()).toBe('2')
  })
})
