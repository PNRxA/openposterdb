import { onScopeDispose, ref, watch, type Ref } from 'vue'

/** What to tell the visitor, and whether trying again may help. */
function explain(status: number): { message: string; retry: boolean } {
  switch (status) {
    case 400:
      return { message: "The server can't make this image. Check the title ID.", retry: false }
    case 401:
      return { message: 'The free API key is no longer enabled on this server.', retry: false }
    case 404:
      return { message: 'Not found. Check the title ID, or try another image type.', retry: false }
    default:
      return { message: `Server error (${status}).`, retry: true }
  }
}

/**
 * Loads the image behind `url`, waiting for changes to settle. Only the answer
 * for the current URL is ever shown: a change aborts the request in flight, and
 * while the new image loads `status` is 'loading' so the old one can be marked.
 */
export function useLivePreview(url: Ref<string | null>, delay = 400) {
  const status = ref<'idle' | 'loading' | 'ready' | 'error'>('idle')
  const src = ref('')
  const error = ref('')
  const canRetry = ref(false)

  let timer: ReturnType<typeof setTimeout> | undefined
  let request: AbortController | undefined

  function show(next: string) {
    if (src.value) URL.revokeObjectURL(src.value)
    src.value = next
  }

  function stop() {
    clearTimeout(timer)
    request?.abort()
    request = undefined
  }

  async function load(target: string) {
    const mine = (request = new AbortController())
    try {
      const res = await fetch(target, { signal: mine.signal })
      const blob = res.ok ? await res.blob() : null
      if (request !== mine) return
      if (!blob) {
        const { message, retry } = explain(res.status)
        return fail(message, retry)
      }
      show(URL.createObjectURL(blob))
      status.value = 'ready'
    } catch {
      if (request === mine) fail("Couldn't reach the server.", true)
    }
  }

  function fail(message: string, retry: boolean) {
    show('')
    error.value = message
    canRetry.value = retry
    status.value = 'error'
  }

  function retry() {
    if (!url.value) return
    stop()
    status.value = 'loading'
    load(url.value)
  }

  watch(url, (next, previous) => {
    stop()
    if (!next) {
      show('')
      status.value = 'idle'
      return
    }
    status.value = 'loading'
    if (previous) timer = setTimeout(() => load(next), delay)
    else load(next)
  }, { immediate: true })

  onScopeDispose(() => {
    stop()
    show('')
  })

  return { status, src, error, canRetry, retry }
}
