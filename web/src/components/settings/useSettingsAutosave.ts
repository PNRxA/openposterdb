import { onBeforeUnmount, reactive, ref, watch } from 'vue'
import { useEventListener } from '@vueuse/core'
import type { SaveSettingsPayload } from '@/lib/api'
import { toEditable, type RenderSettings } from './model'

export interface SettingsSource {
  settings: RenderSettings
  /** Reads the settings as they are on the server now. Null when that fails. */
  loadSettings: () => Promise<RenderSettings | null>
  /** Saves only these fields. Resolves to all settings as saved, or to an error message. */
  saveSettings: (changes: Partial<SaveSettingsPayload>) => Promise<RenderSettings | string>
  resetSettings?: () => Promise<boolean>
}

const SAVED_NOTE_MS = 2000
const KEYS = Object.keys(toEditable({})) as (keyof SaveSettingsPayload)[]

/** The fields of `a` that are different in `b`. */
function difference(a: SaveSettingsPayload, b: SaveSettingsPayload): Partial<SaveSettingsPayload> {
  return Object.fromEntries(KEYS.filter((key) => a[key] !== b[key]).map((key) => [key, a[key]]))
}

/**
 * Editable settings that save themselves. Only what was changed here is sent, as
 * the rest may have been changed elsewhere since. One save runs at a time; edits
 * made meanwhile go out together in the next one. A failed save restores what
 * the server has. Coming back to the page reads the settings again.
 */
export function useSettingsAutosave(source: SettingsSource) {
  const current = ref<RenderSettings>(source.settings)
  // What the server has, normalized like `edit`, so that only edits differ.
  let saved = toEditable(source.settings)
  const edit = reactive({ ...saved })
  const saving = ref(false)
  const status = ref<'idle' | 'saving' | 'saved' | 'error'>('idle')
  const error = ref('')
  let savedTimer: ReturnType<typeof setTimeout> | undefined
  /** Counts saves and resets, to tell when settings read meanwhile are out of date. */
  let writes = 0

  const changes = () => difference(edit, saved)
  const hasChanges = () => Object.keys(changes()).length > 0

  /** Take over what the server has, except in fields edited since they were `shown`. */
  function show(s: RenderSettings, shown: SaveSettingsPayload) {
    const edited = difference(edit, shown)
    current.value = s
    saved = toEditable(s)
    Object.assign(edit, saved, edited)
  }

  function setStatus(next: typeof status.value, message = '') {
    clearTimeout(savedTimer)
    status.value = next
    error.value = message
    if (next === 'saved') savedTimer = setTimeout(() => (status.value = 'idle'), SAVED_NOTE_MS)
  }

  async function save() {
    if (saving.value) return
    saving.value = true
    writes++
    setStatus('saving')
    try {
      do {
        const sent = { ...edit }
        const result = await source.saveSettings(changes()).catch(() => 'Failed to save')
        if (typeof result !== 'string') {
          show(result, sent)
          if (!hasChanges()) setStatus('saved')
        } else if (!hasChanges() || !Object.keys(difference(edit, sent)).length) {
          Object.assign(edit, saved)
          setStatus('error', result)
        }
        // After a failure, newer edits go out together with the ones that failed.
      } while (hasChanges())
    } finally {
      saving.value = false
    }
  }

  async function reset() {
    if (!source.resetSettings || saving.value) return
    saving.value = true
    writes++
    setStatus('saving')
    try {
      const done = await source.resetSettings().catch(() => false)
      const loaded = done ? await source.loadSettings().catch(() => null) : null
      if (loaded) {
        show(loaded, { ...edit })
        setStatus('saved')
      } else {
        setStatus('error', done ? 'Settings were reset, but could not be loaded' : 'Failed to reset')
      }
    } finally {
      saving.value = false
    }
    // Only possible after a failed reset: a successful one replaced every edit.
    if (hasChanges()) void save()
  }

  let reloading = false
  async function reload() {
    if (reloading || saving.value || document.visibilityState === 'hidden') return
    reloading = true
    const before = writes
    const loaded = await source.loadSettings().catch(() => null)
    reloading = false
    if (loaded && writes === before) show(loaded, saved)
  }
  // Going to another window does not hide the page, and a return to the tab does
  // not always focus it.
  useEventListener(document, 'visibilitychange', reload)
  useEventListener(window, 'focus', reload)

  watch(edit, () => {
    if (hasChanges()) void save()
  })

  // New settings from outside, e.g. a refresh. A save brings its own.
  watch(
    () => source.settings,
    (s) => {
      if (!saving.value) show(s, saved)
    },
  )

  onBeforeUnmount(() => clearTimeout(savedTimer))

  return { edit, current, saving, status, error, reset }
}
