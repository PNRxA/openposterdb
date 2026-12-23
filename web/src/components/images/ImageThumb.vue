<script setup lang="ts">
import { onScopeDispose, ref, shallowRef, watch } from 'vue'
import { useIntersectionObserver } from '@vueuse/core'
import { ImageOff } from 'lucide-vue-next'
import type { ImageKind } from '@/lib/cacheKey'
import { encodeKey } from './rows'
import { enqueueThumb } from './thumbQueue'

const props = defineProps<{
  kind: ImageKind
  cacheKey: string
  /** A new value means new bytes under the same key. */
  version: number
  load: (cacheKey: string) => Promise<Response>
  /** Leave empty where the title ID stands next to it. */
  alt?: string
}>()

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
  const current = request
  const { cacheKey, load } = props
  dequeue = enqueueThumb(async () => {
    try {
      const res = await load(encodeKey(cacheKey))
      const blob = res.ok ? await res.blob() : null
      if (current !== request) return
      if (blob) url.value = URL.createObjectURL(blob)
      else failed.value = true
    } catch {
      if (current === request) failed.value = true
    }
  })
}

watch(
  [visible, () => props.cacheKey, () => props.version],
  () => {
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
      @error="failed = true; release()"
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
