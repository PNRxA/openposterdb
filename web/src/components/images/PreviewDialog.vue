<script setup lang="ts">
import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Skeleton } from '@/components/ui/skeleton'
import type { ImageKind } from '@/lib/cacheKey'
import {
  loadFailed,
  loadPreview,
  notStored,
  renderPreview,
  type PreviewResult,
  type PreviewSource,
  type PreviewStep,
} from './previewSource'
import { useReturnFocus } from './useReturnFocus'

export interface PreviewTarget {
  key: string
  /** Bytes already at hand, e.g. from a fetch; otherwise the image is loaded by its key. */
  blob?: Blob
}

const props = defineProps<{
  kind: ImageKind
  target: PreviewTarget | null
  imageFn: (key: string) => Promise<Response>
  /** Has a server without image files make the image again. */
  renderFn: (key: string) => Promise<Response>
}>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const url = shallowRef<string | null>(null)
const loading = ref(false)
const step = ref<PreviewStep>('server')
const problem = ref('')
const note = ref('')
let from: PreviewStep = 'server'
let request = 0
let controller = new AbortController()

/** The later steps can take seconds, so they say what is going on. */
const status = computed(() => {
  if (!loading.value) return note.value
  return {
    server: '',
    cdn: 'Loading the copy from the CDN.',
    render: `The server is making this ${props.kind} again. This can take several seconds.`,
  }[step.value]
})

function release() {
  request++
  controller.abort()
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = null
}

async function run(key: string, load: (source: PreviewSource) => Promise<PreviewResult | null>) {
  release()
  const current = request
  controller = new AbortController()
  problem.value = ''
  note.value = ''
  step.value = 'server'
  loading.value = true
  const result = await load({
    kind: props.kind,
    key,
    imageFn: props.imageFn,
    renderFn: props.renderFn,
    signal: controller.signal,
    // Once closed, don't have the server make an image that nobody sees.
    begin(next) {
      if (current !== request || !open.value) return false
      step.value = next
      return true
    },
  })
  if (current !== request) return
  loading.value = false
  if (!result) return
  if ('problem' in result) {
    problem.value = result.problem
    return
  }
  url.value = URL.createObjectURL(result.blob)
  from = result.from
  note.value = result.note ?? ''
}

function show({ key, blob }: PreviewTarget) {
  run(key, blob ? async () => ({ blob, from: 'server' }) : loadPreview)
}

/** An empty or damaged image is as good as none. */
function onUndecodable() {
  if (from === 'cdn' && props.target) {
    run(props.target.key, renderPreview)
    return
  }
  release()
  note.value = ''
  problem.value = from === 'render' ? loadFailed(props.kind) : notStored(props.kind)
}

watch(
  [() => props.target, open],
  ([target, isOpen], [previous]) => {
    // A CDN that hangs must not be what a reopened dialog still waits for.
    if (!isOpen && loading.value && step.value === 'cdn') {
      release()
      loading.value = false
    }
    // Opening the same image again retries it if it failed or was closed before the end.
    if (target && (target !== previous || (isOpen && !url.value && !loading.value))) show(target)
  },
  { immediate: true },
)
onScopeDispose(release)

const widthClass = computed(
  () => ({ poster: 'sm:max-w-md', logo: 'sm:max-w-md', backdrop: 'sm:max-w-2xl', episode: 'sm:max-w-xl' })[props.kind],
)
const skeletonClass = computed(
  () =>
    ({
      poster: 'h-[400px] w-[270px]',
      logo: 'h-[200px] w-[400px]',
      backdrop: 'h-[270px] w-[480px]',
      episode: 'h-[270px] w-[480px]',
    })[props.kind],
)
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent :class="widthClass" :aria-describedby="undefined" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle class="min-w-0 pr-8 font-mono text-sm break-all">{{ target?.key }}</DialogTitle>
      </DialogHeader>
      <div
        class="flex min-h-[200px] min-w-0 items-center justify-center"
        :class="kind === 'logo' && url && 'rounded-md bg-[#7d8491] p-4'"
      >
        <Skeleton v-if="loading" class="max-w-full" :class="skeletonClass" />
        <img
          v-else-if="url"
          :src="url"
          :alt="target?.key"
          class="max-h-[70vh] max-w-full rounded-md object-contain"
          @error="onUndecodable"
        >
        <p v-else class="text-sm text-muted-foreground" role="alert">{{ problem }}</p>
      </div>
      <!-- Always mounted, so screen readers announce each change. -->
      <p role="status" :class="status ? 'text-center text-sm text-muted-foreground' : 'sr-only'">
        <Loader2 v-if="loading && status" class="mr-1.5 inline size-4 animate-spin align-text-bottom" aria-hidden="true" />{{ status }}
      </p>
    </DialogContent>
  </Dialog>
</template>
