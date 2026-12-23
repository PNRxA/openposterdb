<script setup lang="ts">
import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Skeleton } from '@/components/ui/skeleton'
import type { ImageKind } from '@/lib/cacheKey'
import { encodeKey } from './rows'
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
}>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const url = shallowRef<string | null>(null)
const loading = ref(false)
const problem = ref('')
let request = 0
const NOT_STORED = `This ${props.kind} is not stored on the server.`

function release() {
  request++
  if (url.value) URL.revokeObjectURL(url.value)
  url.value = null
}

async function show(target: PreviewTarget) {
  release()
  const current = request
  problem.value = ''
  if (target.blob) {
    url.value = URL.createObjectURL(target.blob)
    loading.value = false
    return
  }
  loading.value = true
  let blob: Blob | null = null
  let missing = false
  try {
    const res = await props.imageFn(encodeKey(target.key))
    if (res.ok) blob = await res.blob()
    missing = res.status === 404
  } catch {
    // Reported below as a failed load.
  }
  if (current !== request) return
  if (blob) url.value = URL.createObjectURL(blob)
  // Rows can outlive their files, and with an external cache there never are any.
  else problem.value = missing ? NOT_STORED : `Failed to load ${props.kind}`
  loading.value = false
}

/** An empty or damaged file is as good as none. */
function onUndecodable() {
  release()
  problem.value = NOT_STORED
}

watch(
  [() => props.target, open],
  ([target, isOpen], [previous]) => {
    // Opening the same image again retries it if it failed.
    if (target && (target !== previous || (isOpen && problem.value))) show(target)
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
    </DialogContent>
  </Dialog>
</template>
