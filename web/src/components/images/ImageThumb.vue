<script setup lang="ts">
import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { useIntersectionObserver } from '@vueuse/core'
import { ImageDown, ImageOff } from 'lucide-vue-next'
import type { ImageKind } from '@/lib/cacheKey'
import { encodeKey } from './rows'
import { enqueueThumb } from './thumbQueue'

const props = withDefaults(defineProps<{
  kind: ImageKind
  cacheKey: string
  /** A new value means new bytes under the same key. */
  version: number
  load: (cacheKey: string) => Promise<Response>
  /** Leave empty where the title ID stands next to it. */
  alt?: string
  /** False: don't ask for it, as the server would answer that it has no copy. */
  inMemory?: boolean
  // Without a default Vue makes an absent boolean false.
}>(), { inMemory: undefined })

const root = ref<HTMLElement>()
const visible = ref(false)
const url = shallowRef<string | null>(null)
const failed = ref(false)
/** Was in memory when the list was made, but not any more. */
const evicted = ref(false)
const openToLoad = computed(() => !url.value && (props.inMemory === false || evicted.value))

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
let dequeue = () => {}

function release() {
  request++
  dequeue()
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = null
}

function start() {
  release()
  failed.value = false
  evicted.value = false
  if (props.inMemory === false) return
  const current = request
  const { cacheKey, load, inMemory } = props
  dequeue = enqueueThumb(async () => {
    try {
      const res = await load(encodeKey(cacheKey))
      const blob = res.ok ? await res.blob() : null
      if (current !== request) return
      if (blob) url.value = URL.createObjectURL(blob)
      else if (inMemory && res.status === 404) evicted.value = true
      else failed.value = true
    } catch {
      if (current === request) failed.value = true
    }
  })
}

watch(
  [visible, () => props.cacheKey, () => props.version, () => props.inMemory],
  ([, cacheKey, version], [, previousKey, previousVersion]) => {
    // An image that is shown stays when only the server's own copy comes or goes.
    if (url.value && cacheKey === previousKey && version === previousVersion) return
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
      openToLoad ? '@container border border-dashed border-input bg-muted' : kind === 'logo' ? 'bg-[#7d8491]' : 'bg-muted',
    ]"
  >
    <img
      v-if="url"
      :src="url"
      :alt="alt ?? ''"
      :class="kind === 'logo' ? 'size-[80%] object-contain' : 'size-full object-cover'"
      @error="failed = true; release()"
    >
    <!-- Small thumbnails show just the icon; screen readers get the words in any case. -->
    <span
      v-else-if="openToLoad"
      title="Not in the server's memory. Open to load."
      data-testid="thumb-open-to-load"
      class="grid size-full place-content-center justify-items-center gap-0.5 text-xs text-muted-foreground"
    >
      <ImageDown class="size-5" aria-hidden="true" />
      <span class="sr-only @min-[5.5rem]:not-sr-only">Open to load</span>
    </span>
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
