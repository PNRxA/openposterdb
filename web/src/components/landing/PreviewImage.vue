<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import BlurImage from '@/components/BlurImage.vue'
import { Button } from '@/components/ui/button'
import type { ExampleImage } from './examples'
import type { ImageType } from './useImageOptions'
import { useLivePreview } from './useLivePreview'

/**
 * One image of the builder: rendered by this server when `liveUrl` is set,
 * otherwise the bundled `example`, which always carries a note saying so.
 */
const props = defineProps<{
  type: ImageType
  /** Null when there is nothing valid to request. */
  liveUrl: string | null
  /** The URL to request isn't known yet. */
  pending?: boolean
  /** Set when visitors can't render images here. */
  example: ExampleImage | null
  alt: string
  eager?: boolean
  /** The large preview; the small ones say less. */
  main?: boolean
}>()

// The small previews wait until they are scrolled near.
const root = ref<HTMLElement>()
const near = ref(!!props.eager || typeof IntersectionObserver === 'undefined')
let observer: IntersectionObserver | undefined
onMounted(() => {
  if (near.value) return
  observer = new IntersectionObserver(([entry]) => {
    if (!entry?.isIntersecting) return
    near.value = true
    observer?.disconnect()
  }, { rootMargin: '300px' })
  observer.observe(root.value!)
})
onBeforeUnmount(() => observer?.disconnect())

const requestUrl = computed(() => (near.value && !props.example ? props.liveUrl : null))
const { status: requestStatus, src, error, canRetry, retry } = useLivePreview(requestUrl)
const status = computed(() => (props.pending ? 'loading' : requestStatus.value))

const announcement = computed(() => {
  if (props.example || !props.main) return ''
  return { idle: '', loading: 'Updating preview', ready: 'Preview updated', error: error.value }[status.value]
})

const frame = computed(
  () => ({ poster: 'aspect-[2/3]', logo: 'aspect-[780/496]', backdrop: 'aspect-video', episode: 'aspect-video' })[props.type],
)
</script>

<template>
  <div ref="root" data-testid="preview" :aria-busy="status === 'loading'">
    <BlurImage
      v-if="example"
      :key="example.src"
      :src="example.src"
      :alt="example.alt"
      :width="example.width"
      :height="example.height"
      :eager="eager"
      :fit="type === 'logo' ? 'contain' : 'cover'"
      :class="type !== 'logo' && 'rounded-sm'"
    />
    <div v-else class="relative" :class="frame">
      <img
        v-if="src"
        :src="src"
        :alt="alt"
        class="absolute inset-0 size-full object-contain transition-opacity"
        :class="[status === 'loading' && 'opacity-40', type !== 'logo' && 'rounded-sm']"
      />
      <div
        v-if="status !== 'ready'"
        class="absolute inset-0 grid place-content-center justify-items-center gap-3 rounded-sm p-4 text-center text-sm text-balance"
        :class="!src && 'border border-dashed border-input'"
      >
        <span
          v-if="status === 'loading'"
          class="inline-flex items-center gap-2 rounded-md bg-background px-3 py-1.5 font-medium shadow-sm"
        >
          <Loader2 class="size-4 animate-spin" aria-hidden="true" />
          {{ src ? 'Updating' : 'Loading' }}
        </span>
        <template v-else-if="status === 'error'">
          <p class="text-destructive">{{ main ? error : 'Not available for this title.' }}</p>
          <Button v-if="canRetry" variant="outline" @click="retry">Try again</Button>
        </template>
        <p v-else class="text-muted-foreground">No preview</p>
      </div>
    </div>
    <span class="sr-only" role="status">{{ announcement }}</span>
  </div>
</template>
