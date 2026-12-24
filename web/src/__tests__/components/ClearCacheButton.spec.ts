import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises, type VueWrapper } from '@vue/test-utils'
import ClearCacheButton from '@/components/ClearCacheButton.vue'

const mockAdminApi = vi.hoisted(() => ({ purgeAll: vi.fn() }))
vi.mock('@/lib/api', () => ({ adminApi: mockAdminApi }))

function mountButton() {
  return mount(ClearCacheButton, {
    global: {
      stubs: {
        Button: {
          template: '<button :disabled="disabled" @click="$emit(\'click\')"><slot /></button>',
          props: ['disabled', 'variant', 'size'],
          emits: ['click'],
        },
        Dialog: { template: '<div v-if="open"><slot /></div>', props: ['open'] },
        DialogContent: { template: '<div><slot /></div>' },
        DialogHeader: { template: '<div><slot /></div>' },
        DialogTitle: { template: '<div><slot /></div>' },
        DialogDescription: { template: '<div><slot /></div>' },
        Trash2: { template: '<span />' },
        Loader2: { template: '<span />' },
      },
    },
  })
}

async function openAndConfirm(wrapper: ReturnType<typeof mountButton>) {
  // Only the trigger is shown until clicked (dialog is closed).
  await wrapper.find('button').trigger('click')
  await flushPromises()
  const clearButtons = wrapper.findAll('button').filter((b) => b.text().trim() === 'Clear cache')
  await clearButtons[clearButtons.length - 1]!.trigger('click') // the dialog confirm
  await flushPromises()
}

describe('ClearCacheButton', () => {
  beforeEach(() => vi.clearAllMocks())

  it('does not show the dialog until the button is clicked', () => {
    mockAdminApi.purgeAll.mockReturnValue(new Promise(() => {}))
    const wrapper = mountButton()
    expect(wrapper.findAll('button').length).toBe(1)
  })

  it('clears the cache and emits a summary message', async () => {
    mockAdminApi.purgeAll.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ ok: true, external_cache_only: false, dirs_cleared: 4, meta_deleted: 1800042, ratings_deleted: 5 }),
    })
    const wrapper = mountButton()

    await openAndConfirm(wrapper)

    expect(mockAdminApi.purgeAll).toHaveBeenCalledTimes(1)
    const cleared = wrapper.emitted('cleared')
    expect(cleared).toBeTruthy()
    expect(cleared![0]![0]).toContain('Cache cleared')
    expect(cleared![0]![0]).toContain('1,800,042')
  })

  it('emits the partial-purge message under external cache only', async () => {
    mockAdminApi.purgeAll.mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ ok: true, external_cache_only: true, dirs_cleared: 0, meta_deleted: 0, ratings_deleted: 0 }),
    })
    const wrapper = mountButton()

    await openAndConfirm(wrapper)

    expect(wrapper.emitted('cleared')![0]![0]).toBe(
      'Cache cleared on the server. The CDN keeps its old copies until they expire or are purged there.',
    )
  })

  it('shows an error and does not emit cleared on failure', async () => {
    mockAdminApi.purgeAll.mockResolvedValue({
      ok: false,
      status: 500,
      json: () => Promise.resolve({ error: 'boom' }),
    })
    const wrapper = mountButton()

    await openAndConfirm(wrapper)

    expect(wrapper.emitted('cleared')).toBeFalsy()
    expect(wrapper.text()).toContain('boom. The server may still be clearing.')
  })
})

describe('ClearCacheButton dialog', () => {
  let wrapper: VueWrapper
  let finish: (res: unknown) => void

  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')
  const checkbox = () => dialog()!.querySelector<HTMLButtonElement>('[role="checkbox"]')!
  const button = (name: string) =>
    [...dialog()!.querySelectorAll('button')].find((b) => b.textContent!.trim() === name)
  const pressEscape = () =>
    dialog()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  const clickOutside = () => document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }))

  async function click(element: HTMLElement) {
    element.click()
    await flushPromises()
  }
  async function open() {
    await click(wrapper.find('button').element)
    // Clicks outside only count from the next task on.
    await new Promise((resolve) => setTimeout(resolve))
  }

  beforeEach(async () => {
    vi.clearAllMocks()
    mockAdminApi.purgeAll.mockImplementation(() => new Promise((resolve) => (finish = resolve)))
    wrapper = mount(ClearCacheButton, { attachTo: document.body })
    await open()
  })
  afterEach(() => wrapper.unmount())

  it('is described by its text', () => {
    const description = document.getElementById(dialog()!.getAttribute('aria-describedby')!)
    expect(description?.textContent).toContain('This removes every cached poster')
  })

  it.each([
    ['the button', true],
    // Safari does not focus a button on a click.
    ['the page heading if the button had no focus', false],
  ])('gives focus to %s when it closes', async (_, focused) => {
    const main = document.createElement('main')
    main.innerHTML = '<h1>Dashboard</h1>'
    document.body.append(main)
    await click(button('Cancel')!)
    const opener = wrapper.find('button').element
    if (focused) opener.focus()
    else (document.activeElement as HTMLElement).blur()
    await open()
    expect(dialog()!.contains(document.activeElement)).toBe(true)
    await click(button('Cancel')!)
    // The dialog gives focus back in a later task.
    await vi.waitFor(() => expect(document.activeElement).toBe(focused ? opener : main.querySelector('h1')))
    main.remove()
  })

  it('keeps the ratings index by default', async () => {
    expect(checkbox().getAttribute('aria-checked')).toBe('false')
    await click(button('Clear cache')!)
    expect(mockAdminApi.purgeAll.mock.calls).toEqual([[false]])
  })

  it('clears the ratings index if asked to, by a click on the label too', async () => {
    await click(dialog()!.querySelector('label')!)
    expect(checkbox().getAttribute('aria-checked')).toBe('true')
    await click(button('Clear cache')!)
    expect(mockAdminApi.purgeAll.mock.calls).toEqual([[true]])
    expect(checkbox().disabled).toBe(true)
  })

  it('forgets the choice when it is opened again', async () => {
    await click(checkbox())
    expect(checkbox().getAttribute('aria-checked')).toBe('true')
    await click(button('Cancel')!)
    expect(dialog()).toBeNull()
    await open()
    expect(checkbox().getAttribute('aria-checked')).toBe('false')
  })

  it.each([
    ['Escape', pressEscape],
    ['a click outside', clickOutside],
  ])('stays open on %s while it runs, so an error is not lost', async (_, requestClose) => {
    await click(button('Clear cache')!)
    expect(button('Close')).toBeUndefined()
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
    await click(button('Clear cache')!)
    expect(dialog()!.querySelectorAll('button:not(:disabled)')).toHaveLength(1)
    await click(button('Clear cache')!)
    expect(mockAdminApi.purgeAll).toHaveBeenCalledTimes(1)
  })
})
