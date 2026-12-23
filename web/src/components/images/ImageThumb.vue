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
  // Without a default Vue makes an absent boolean false.
}>(), { inMemory: undefined })

const root = ref<HTMLElement>()
const visible = ref(false)
const url = shallowRef<string | null>(null)
const failed = ref(false)

const { stop } = useIntersectionObserver(
  root,
  (entries) => {
    if (entries.some((entry) => entry.isIntersecting)) show()
  },
  { rootMargin: '300px 0px' },
)
function show() {
  visible.value = true
  stop()
}
if (!('IntersectionObserver' in globalThis)) show()

let request = 0
let loading = false
let from: PreviewStep = 'server'
let dequeue = () => {}
let controller = new AbortController()

function release() {
  request++
  loading = false
  dequeue()
  controller.abort()
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = null
}

function finish(blob: Blob | null, step: PreviewStep = 'server') {
  loading = false
  from = step
  if (blob) url.value = URL.createObjectURL(blob)
  else failed.value = true
}

function start() {
  release()
  failed.value = false
  loading = true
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
      if (res.status === 404 && props.inMemory !== undefined) loadFullImage(loadPreview)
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
  release()
  if (from === 'cdn') {
    loading = true
    loadFullImage(renderPreview)
  } else {
    failed.value = true
  }
}

watch(
  [visible, () => props.cacheKey, () => props.version, () => props.inMemory],
  ([, cacheKey, version, inMemory], [, previousKey, previousVersion]) => {
    if (cacheKey === previousKey && version === previousVersion) {
      // An image that is shown stays when only the server's own copy comes or goes.
      if (url.value) return
      // One that is on its way only starts over if the server now has it at hand.
      if (loading && !inMemory) return
    }
    if (visible.value) start()
  },
  { immediate: true },
)
onScopeDispose(release)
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
      v-else-if="failed"
      :role="alt ? 'img' : undefined"
      :aria-label="alt ? `${alt}: not available` : undefined"
      :aria-hidden="!alt || undefined"
      title="Image not available"
      data-testid="thumb-missing"
      :class="kind === 'logo' ? 'text-white' : 'text-muted-foreground'"
    ><ImageOff class="size-5" aria-hidden="true" /></span>
  </span>
</template>
