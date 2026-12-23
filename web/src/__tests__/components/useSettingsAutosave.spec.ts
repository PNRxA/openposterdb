import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { defineComponent, reactive } from 'vue'
import { enableAutoUnmount, flushPromises, mount } from '@vue/test-utils'
import { toEditable, type RenderSettings } from '@/components/settings/model'
import { useSettingsAutosave, type SettingsSource } from '@/components/settings/useSettingsAutosave'

enableAutoUnmount(afterEach)

/** As a server that knows fewer rating sources and leaves gaps would answer. */
const initial = { lang: '', ratings_order: 'mal,imdb', ratings_limit: 3, fanart_available: true } as RenderSettings

/** A server whose answers wait for `answer()`, holding what is stored at that moment. */
function setup(overrides: Partial<SettingsSource> = {}) {
  let stored = { ...initial }
  const waiting: ((failure?: string) => void)[] = []
  const saveSettings = vi.fn<SettingsSource['saveSettings']>(
    (changes) =>
      new Promise((resolve) =>
        waiting.push((failure) => {
          if (!failure) stored = { ...stored, ...changes }
          resolve(failure ?? { ...stored })
        }),
      ),
  )
  const loadSettings = vi.fn<SettingsSource['loadSettings']>(async () => ({ ...stored }))
  const source = reactive({ settings: { ...stored }, saveSettings, loadSettings, ...overrides }) as SettingsSource
  let form!: ReturnType<typeof useSettingsAutosave>
  mount(defineComponent({ setup: () => ((form = useSettingsAutosave(source)), () => null) }))
  return {
    ...form,
    source,
    saveSettings,
    loadSettings,
    async change(patch: Partial<RenderSettings>) {
      Object.assign(form.edit, patch)
      await flushPromises()
    },
    async answer(failure?: string) {
      waiting.shift()!(failure)
      await flushPromises()
    },
    /** Someone else saves. */
    elsewhere(patch: Partial<RenderSettings>) {
      stored = { ...stored, ...patch }
    },
    stored: () => stored,
  }
}

async function comeBack(target: EventTarget = window, event = 'focus') {
  target.dispatchEvent(new Event(event))
  await flushPromises()
}

describe('useSettingsAutosave', () => {
  let visibility: DocumentVisibilityState
  beforeEach(() => {
    visibility = 'visible'
    vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility)
  })
  afterEach(() => vi.restoreAllMocks())

  // --- What is sent ---

  it('sends only the fields that were changed', async () => {
    const s = setup()
    await s.change({ textless: true })
    expect(s.saveSettings).toHaveBeenCalledExactlyOnceWith({ textless: true })
  })

  it('neither saves nor sends what only filling in the gaps has changed', async () => {
    const s = setup()
    expect(s.edit).toMatchObject({ lang: 'en', ratings_order: expect.stringMatching(/^mal,imdb,.+/) })
    await flushPromises()
    s.source.settings = { ...initial, ratings_order: 'imdb' }
    await flushPromises()
    await comeBack()
    expect(s.saveSettings).not.toHaveBeenCalled()

    await s.change({ textless: true })
    await s.answer()
    expect(s.saveSettings.mock.calls).toEqual([[{ textless: true }]])
  })

  it('sends nothing for a change that is taken back at once', async () => {
    const s = setup()
    Object.assign(s.edit, { textless: true })
    await s.change({ textless: false })
    expect(s.saveSettings).not.toHaveBeenCalled()
  })

  // --- What a save answers ---

  it('shows what was changed elsewhere after a save, without sending it back', async () => {
    const s = setup()
    s.elsewhere({ ratings_limit: 7, poster_fit: 'blur' })
    await s.change({ textless: true })
    await s.answer()
    expect(s.edit).toMatchObject({ textless: true, ratings_limit: 7, poster_fit: 'blur' })
    expect(s.status.value).toBe('saved')
    expect(s.saveSettings).toHaveBeenCalledTimes(1)
  })

  it('takes the saved value where the server corrected it', async () => {
    const s = setup({ saveSettings: async () => ({ ...initial, backdrop_edge_inset_x: 50 }) })
    await s.change({ backdrop_edge_inset_x: 99 })
    expect(s.edit.backdrop_edge_inset_x).toBe(50)
  })

  it('keeps edits made during a save over its answer, and sends those next', async () => {
    const s = setup()
    s.elsewhere({ ratings_limit: 7, lang: 'fr' })
    await s.change({ textless: true })
    await s.change({ lang: 'de' })
    await s.answer()
    expect(s.edit).toMatchObject({ textless: true, lang: 'de', ratings_limit: 7 })
    expect(s.saveSettings.mock.calls).toEqual([[{ textless: true }], [{ lang: 'de' }]])
    await s.answer()
    expect(s.stored()).toMatchObject({ textless: true, lang: 'de', ratings_limit: 7 })
  })

  it('saves the old value again if a field was changed back while it was saved', async () => {
    const s = setup()
    await s.change({ textless: true })
    await s.change({ textless: false })
    await s.answer()
    expect(s.edit.textless).toBe(false)
    expect(s.saveSettings).toHaveBeenLastCalledWith({ textless: false })
    await s.answer()
    expect(s.stored().textless).toBe(false)
    expect(s.status.value).toBe('saved')
  })

  // --- Failures ---

  it('restores what the server has when a save fails', async () => {
    const s = setup()
    await s.change({ textless: true, ratings_limit: 7 })
    await s.answer('No')
    expect({ ...s.edit }).toEqual(toEditable(initial))
    expect([s.status.value, s.error.value, s.saving.value]).toEqual(['error', 'No', false])
    expect(s.saveSettings).toHaveBeenCalledTimes(1)
  })

  it('sends a failed change again together with one made meanwhile', async () => {
    const s = setup()
    await s.change({ textless: true })
    await s.change({ lang: 'de' })
    await s.answer('No')
    expect(s.edit).toMatchObject({ textless: true, lang: 'de' })
    expect(s.saveSettings).toHaveBeenLastCalledWith({ textless: true, lang: 'de' })
    await s.answer()
    expect(s.status.value).toBe('saved')
  })

  it('ends with the error if the failed change was taken back meanwhile', async () => {
    const s = setup()
    await s.change({ textless: true })
    await s.change({ textless: false })
    await s.answer('No')
    expect([s.status.value, s.saving.value]).toEqual(['error', false])
    expect(s.saveSettings).toHaveBeenCalledTimes(1)
  })

  // --- Coming back ---

  it.each([
    ['the window gets the focus', () => comeBack()],
    ['the tab is shown', () => comeBack(document, 'visibilitychange')],
  ])('reads the settings again when %s', async (_, back) => {
    const s = setup()
    s.elsewhere({ ratings_limit: 7, is_default: false })
    await back()
    expect(s.edit.ratings_limit).toBe(7)
    expect(s.current.value.is_default).toBe(false)
    expect(s.status.value).toBe('idle')
    expect(s.saveSettings).not.toHaveBeenCalled()
  })

  it('reads nothing when the tab is hidden, or during a save', async () => {
    const s = setup()
    visibility = 'hidden'
    await comeBack(document, 'visibilitychange')
    visibility = 'visible'
    await s.change({ textless: true })
    await comeBack()
    expect(s.loadSettings).not.toHaveBeenCalled()
  })

  it('ignores settings read before a save when they arrive after it', async () => {
    let arrive!: (s: RenderSettings) => void
    const s = setup({ loadSettings: () => new Promise((resolve) => (arrive = resolve)) })
    await comeBack()
    await s.change({ textless: true })
    await s.answer()
    arrive(initial)
    await flushPromises()
    expect(s.edit.textless).toBe(true)
    expect(s.saveSettings).toHaveBeenCalledTimes(1)
  })

  it('ignores settings read before a reset when they arrive after it', async () => {
    let arrive!: (s: RenderSettings) => void
    const s = setup({ resetSettings: async () => true })
    s.loadSettings.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)))
    await comeBack()
    await s.reset()
    arrive({ ...initial, textless: true })
    await flushPromises()
    expect(s.edit.textless).toBe(false)
  })

  it.each([
    ['answers with an error', async () => null],
    ['is lost', () => Promise.reject(new Error('offline'))],
  ])('stays as it is when reading them again %s', async (_, loadSettings) => {
    const s = setup({ loadSettings })
    await comeBack()
    expect({ ...s.edit }).toEqual(toEditable(initial))
    expect([s.status.value, s.error.value]).toEqual(['idle', ''])
  })
})
