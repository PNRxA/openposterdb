<script setup lang="ts">
import { onScopeDispose, ref, shallowRef, watch } from 'vue'
import { useIntersectionObserver } from '@vueuse/core'
import { ImageOff } from 'lucide-vue-next'
import type { ImageKind } from '@/lib/cacheKey'
import { loadPreview, renderPreview, type PreviewResult, type PreviewSource, type PreviewStep } from './previewSource'
import { encodeKey } from './rows'
import { enqueueFullImage, enqueueThumb } from './thumbQueue'

const props = withDefaults(defineProps<{
  kind: ImageKind
  cacheKey: string
  /** A new value means new bytes under the same key. */
  version: number
  /** Loads the small rendition. */
  load: (cacheKey: string) => Promise<Response>
  /** These two are for an image that is not in memory, as in the preview. */
  imageFn: (cacheKey: string) => Promise<Response>
  renderFn: (cacheKey: string) => Promise<Response>
  /** Leave empty where the title ID stands next to it. */
  alt?: string
  /** False: there is no small rendition to ask for. Undefined: the server has files. */
  inMemory?: boolean
  /** When the list was fetched. A failed image is tried again after each fetch. */
  listedAt?: number
  // Without a default Vue makes an absent boolean false.
}>(), { inMemory: undefined })

const root = ref<HTMLElement>()
const visible = ref(!('IntersectionObserver' in globalThis))
useIntersectionObserver(
  root,
  (entries) => {
    visible.value = entries[entries.length - 1]!.isIntersecting
  },
  { rootMargin: '300px 0px' },
)

const url = shallowRef<string | null>(null)
/** `waiting` for the thumbnail to be in view; `loading` includes the time in the queue. */
const state = ref<'waiting' | 'loading' | 'loaded' | 'failed'>('waiting')
/** What to do next, now or when the thumbnail is in view. */
let step = loadFirst
let from: PreviewStep = 'server'
let request = 0
let dequeue = () => false
let controller = new AbortController()

function proceed(next: () => void) {
  step = next
  state.value = 'waiting'
  resume()
}

function resume() {
  if (!visible.value || state.value !== 'waiting') return
  state.value = 'loading'
  step()
}

function cancel() {
  request++
  dequeue()
  controller.abort()
}

function restart() {
  cancel()
  proceed(loadFirst)
}

function show(blob: Blob | null) {
  const previous = url.value
  url.value = blob && URL.createObjectURL(blob)
  if (previous) URL.revokeObjectURL(previous)
}

/** When a newer image can't be loaded, the one that is shown stays: it is most likely the same. */
function finish(blob: Blob | null, source: PreviewStep = 'server') {
  state.value = blob ? 'loaded' : 'failed'
  if (!blob) return
  from = source
  show(blob)
}

function loadFirst() {
  if (props.inMemory === false) loadFullImage(loadPreview)
  else loadThumb()
}

function loadThumb() {
  const current = request
  const { cacheKey, load } = props
  dequeue = enqueueThumb(async () => {
    try {
      const res = await load(encodeKey(cacheKey))
      const blob = res.ok ? await res.blob() : null
      if (current !== request) return
      // Was in memory when the list was made, but not any more.
      if (res.status === 404 && props.inMemory !== undefined) proceed(() => loadFullImage(loadPreview))
      else finish(blob)
    } catch {
      if (current === request) finish(null)
    }
  })
}

/** Get the image the way the preview does. A render that has begun can't be stopped, so it keeps its place in the queue. */
function loadFullImage(loadFrom: (source: PreviewSource) => Promise<PreviewResult | null>) {
  const current = request
  controller = new AbortController()
  const { kind, cacheKey: key, imageFn, renderFn } = props
  const { signal } = controller
  dequeue = enqueueFullImage(async () => {
    const result = await loadFrom({ kind, key, imageFn, renderFn, signal, begin: () => current === request })
    if (current !== request || !result) return
    if ('blob' in result) finish(result.blob, result.from)
    else finish(null)
  })
}

/** An empty or damaged image is as good as none. */
function onUndecodable() {
  show(null)
  // Otherwise it was an older image, and a newer one is already on its way or has failed.
  if (state.value !== 'loaded') return
  if (from === 'cdn') proceed(() => loadFullImage(renderPreview))
  else state.value = 'failed'
}

watch(visible, () => {
  if (visible.value) resume()
  // Rows that were scrolled past must not hold up those in view.
  else if (state.value === 'loading' && dequeue()) state.value = 'waiting'
})

watch(
  [() => props.cacheKey, () => props.version, () => props.inMemory, () => props.listedAt],
  ([cacheKey, version, inMemory, listedAt], [previousKey, previousVersion, previousInMemory, previousListedAt]) => {
    if (cacheKey !== previousKey) {
      show(null)
      restart()
    } else if (version !== previousVersion) {
      restart()
    } else if (state.value === 'failed') {
      // 0: another list is on its way.
      if (inMemory !== previousInMemory || (listedAt && listedAt !== previousListedAt)) restart()
    } else if (state.value !== 'loaded' && inMemory && !previousInMemory) {
      // The server has it at hand now, which is quicker than what is under way.
      restart()
    }
  },
)

resume()
onScopeDispose(() => {
  cancel()
  show(null)
})
</script>

<template>
  <span
    ref="root"
    class="grid shrink-0 place-items-center overflow-hidden rounded-sm"
    :class="[
      kind === 'poster' ? 'aspect-2/3' : 'aspect-video',
      kind === 'logo' ? 'bg-[#7d8491]' : 'bg-muted',
    ]"
  >
    <img
      v-if="url"
      :src="url"
      :alt="alt ?? ''"
      :class="kind === 'logo' ? 'size-[80%] object-contain' : 'size-full object-cover'"
      @error="onUndecodable"
    >
    <span
      v-else-if="state === 'failed'"
      :role="alt ? 'img' : undefined"
      :aria-label="alt ? `${alt}: not available` : undefined"
      :aria-hidden="!alt || undefined"
      title="Image not available"
      data-testid="thumb-missing"
      :class="kind === 'logo' ? 'text-white' : 'text-muted-foreground'"
    ><ImageOff class="size-5" aria-hidden="true" /></span>
    <span
      v-else-if="state === 'loading'"
      aria-hidden="true"
      data-testid="thumb-loading"
      class="size-full animate-pulse"
      :class="kind === 'logo' ? 'bg-white/20' : 'bg-foreground/8'"
    />
  </span>
</template>
