<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import type { ImageKind } from '@/lib/cacheKey'
import { useInvalidateImages } from './kinds'
import { fetchTitle, readError, type FetchFn } from './operations'
import type { PreviewTarget } from './PreviewDialog.vue'
import { useReturnFocus } from './useReturnFocus'

const props = defineProps<{ kind: ImageKind; fetchFn: FetchFn }>()
const emit = defineEmits<{ fetched: [target: PreviewTarget] }>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const idType = ref('imdb')
const idValue = ref('')
const loading = ref(false)
const error = ref('')

watch(open, (isOpen) => {
  if (isOpen) error.value = ''
})

const placeholder = computed(() => {
  if (idType.value === 'tmdb') return props.kind === 'episode' ? 'e.g. episode-1396-S1E1' : 'e.g. movie-550 or series-1396'
  if (idType.value === 'tvdb') return 'e.g. 81189'
  return 'e.g. tt1234567'
})

async function submit() {
  const value = idValue.value.trim()
  if (!value || loading.value) return
  loading.value = true
  error.value = ''
  const type = idType.value
  try {
    const res = await fetchTitle(props.fetchFn, type, value)
    if (!res.ok) {
      error.value = await readError(res)
      return
    }
    // Show the returned bytes: the full cache key of the new variant isn't known here.
    const blob = await res.blob()
    idValue.value = ''
    // Closed while it was loading: the image is cached, but don't pop up a preview.
    if (open.value) emit('fetched', { key: `${type}/${value}`, blob })
    open.value = false
    invalidate(props.kind)
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Fetch failed'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="sm:max-w-sm" :aria-describedby="undefined" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Fetch {{ kind }}</DialogTitle>
      </DialogHeader>
      <form class="grid gap-4" @submit.prevent="submit">
        <div class="grid gap-1.5">
          <Label for="fetch-id-type">ID type</Label>
          <Select v-model="idType">
            <SelectTrigger id="fetch-id-type" class="w-full" data-testid="fetch-id-type-select">
              <SelectValue placeholder="Select ID type" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="imdb">IMDb</SelectItem>
              <SelectItem value="tmdb">TMDb</SelectItem>
              <SelectItem value="tvdb">TVDB</SelectItem>
            </SelectContent>
          </Select>
        </div>
        <div class="grid gap-1.5">
          <Label for="fetch-id-value">ID value</Label>
          <Input
            id="fetch-id-value"
            v-model="idValue"
            :placeholder="placeholder"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            :aria-invalid="!!error || undefined"
            :aria-describedby="error ? 'fetch-error' : undefined"
          />
        </div>
        <p v-if="error" id="fetch-error" role="alert" class="text-sm text-destructive">{{ error }}</p>
        <div class="flex justify-end">
          <Button type="submit" :disabled="loading || !idValue.trim()">
            <Loader2 v-if="loading" class="animate-spin" />
            Fetch
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
