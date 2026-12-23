import { computed, onBeforeUnmount, reactive, watch, type Ref } from 'vue'
import type { SaveSettingsPayload } from '@/lib/api'
import { PREVIEW_ARGS, type ImageKind } from './model'

export interface PreviewState {
  /** Blob URL of the last image that arrived. */
  src: string
  fetching: boolean
  /** Fetched, but the browser has not drawn it yet. */
  decoding: boolean
  error: boolean
}

export type FetchPreview = (kind: ImageKind, settings: SaveSettingsPayload) => Promise<Response>

const DEBOUNCE_MS = 500

/**
 * Preview images, one per type, fetched for the type on screen only. A type
 * keeps its image while another is shown and is fetched again only if settings
 * that affect it have changed.
 */
export function usePreviews(settings: SaveSettingsPayload, kind: Ref<ImageKind>, fetchPreview: FetchPreview) {
  const makeState = (): PreviewState => ({ src: '', fetching: false, decoding: false, error: false })
  const states = reactive<Record<ImageKind, PreviewState>>({
    poster: makeState(),
    logo: makeState(),
    backdrop: makeState(),
    episode: makeState(),
  })
  /** The settings each type's last request was for; a response for others is stale. */
  const requested: Partial<Record<ImageKind, string>> = {}
  let timer: ReturnType<typeof setTimeout> | undefined

  const keyOf = (k: ImageKind) => JSON.stringify(PREVIEW_ARGS[k](settings))
  const key = computed(() => keyOf(kind.value))

  async function load(k: ImageKind) {
    const wanted = keyOf(k)
    if (requested[k] === wanted) return
    requested[k] = wanted
    const state = states[k]
    state.fetching = true
    state.error = false
    try {
      const res = await fetchPreview(k, settings)
      const blob = res.ok ? await res.blob() : null
      if (requested[k] !== wanted) return
      if (!blob) return fail(k)
      if (state.src) URL.revokeObjectURL(state.src)
      state.src = URL.createObjectURL(blob)
      state.decoding = true
      state.fetching = false
    } catch {
      if (requested[k] === wanted) fail(k)
    }
  }

  function fail(k: ImageKind) {
    // Forget the request, so coming back to this type tries again.
    delete requested[k]
    Object.assign(states[k], { error: true, fetching: false, decoding: false })
  }

  watch([kind, key], ([now], [before]) => {
    clearTimeout(timer)
    if (now !== before) void load(now)
    else timer = setTimeout(() => load(now), DEBOUNCE_MS)
  })
  void load(kind.value)

  onBeforeUnmount(() => {
    clearTimeout(timer)
    for (const k of Object.keys(states) as ImageKind[]) {
      delete requested[k]
      if (states[k].src) URL.revokeObjectURL(states[k].src)
    }
  })

  return { states, fail }
}
