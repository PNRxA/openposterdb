import { computed, onBeforeUnmount, reactive, ref, watch } from 'vue'
import type { SaveSettingsPayload } from '@/lib/api'
import { toEditable, type RenderSettings } from './model'

export interface SettingsSource {
  settings: RenderSettings
  /** Reads the settings back after a save or reset. Null when that fails. */
  loadSettings: () => Promise<RenderSettings | null>
  /** Resolves to an error message, or null once saved. */
  saveSettings: (s: SaveSettingsPayload) => Promise<string | null>
  resetSettings?: () => Promise<boolean>
}

const SAVED_NOTE_MS = 2000

/**
 * Editable settings that save themselves. One save runs at a time; edits made
 * meanwhile go out together in the next one. A failed save restores what the
 * server has.
 */
export function useSettingsAutosave(source: SettingsSource) {
  const current = ref<RenderSettings>(source.settings)
  const edit = reactive(toEditable(source.settings))
  const saving = ref(false)
  const status = ref<'idle' | 'saving' | 'saved' | 'error'>('idle')
  const error = ref('')
  let savedTimer: ReturnType<typeof setTimeout> | undefined

  // `settled` is the state last sent to or taken from the server; anything else
  // on screen is an edit still to be saved.
  const snapshot = computed(() => JSON.stringify(edit))
  let settled = snapshot.value
  const hasUnsaved = () => snapshot.value !== settled

  function show(s: RenderSettings) {
    current.value = s
    Object.assign(edit, toEditable(s))
    settled = snapshot.value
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
    setStatus('saving')
    try {
      do {
        settled = snapshot.value
        const payload = { ...edit }
        const failure = await source.saveSettings(payload).catch(() => 'Failed to save')
        if (!failure) {
          const loaded = await source.loadSettings().catch(() => null)
          current.value = loaded ?? { ...current.value, ...payload, is_default: false }
          if (!hasUnsaved()) setStatus('saved')
        } else if (!hasUnsaved()) {
          show(current.value)
          setStatus('error', failure)
        }
      } while (hasUnsaved())
    } finally {
      saving.value = false
    }
  }

  async function reset() {
    if (!source.resetSettings || saving.value) return
    saving.value = true
    setStatus('saving')
    try {
      const done = await source.resetSettings().catch(() => false)
      const loaded = done ? await source.loadSettings().catch(() => null) : null
      if (loaded) {
        show(loaded)
        setStatus('saved')
      } else {
        setStatus('error', done ? 'Settings were reset, but could not be loaded' : 'Failed to reset')
      }
    } finally {
      saving.value = false
    }
    // Only possible after a failed reset: a successful one replaced every edit.
    if (hasUnsaved()) void save()
  }

  watch(snapshot, () => {
    if (hasUnsaved()) void save()
  })

  // New settings from outside, e.g. a refresh. Never over an edit in progress.
  watch(
    () => source.settings,
    (s) => {
      if (!saving.value && !hasUnsaved()) show(s)
    },
  )

  onBeforeUnmount(() => clearTimeout(savedTimer))

  return { edit, current, saving, status, error, reset }
}
