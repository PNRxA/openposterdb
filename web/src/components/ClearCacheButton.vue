<script setup lang="ts">
import { ref, useId } from 'vue'
import { Trash2, Loader2 } from 'lucide-vue-next'
import { adminApi } from '@/lib/api'
import { clearProblem, problemOf } from '@/components/images/operations'
import { CDN_KEEPS_COPIES } from '@/components/images/rows'
import { useReturnFocus } from '@/components/images/useReturnFocus'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'

withDefaults(defineProps<{ size?: 'sm' | 'default' }>(), { size: 'default' })
const emit = defineEmits<{ cleared: [message: string] }>()

const open = ref(false)
const returnFocus = useReturnFocus(open)
const loading = ref(false)
const error = ref('')
const ratingsIndex = ref(false)
const id = useId()

// Stays open while it runs, so the result is not lost.
function onOpenChange(value: boolean) {
  if (!loading.value) open.value = value
}

async function confirmClear() {
  if (loading.value) return
  loading.value = true
  error.value = ''

  try {
    const res = await adminApi.purgeAll(ratingsIndex.value)
    if (!res.ok) {
      error.value = clearProblem(await problemOf(res))
      return
    }
    const body = await res.json()
    const message = body.external_cache_only
      ? `Cache cleared on the server. ${CDN_KEEPS_COPIES}`
      : `Cache cleared — removed ${body.meta_deleted.toLocaleString()} cached image${body.meta_deleted === 1 ? '' : 's'}.`
    open.value = false
    emit('cleared', message)
  } catch (e) {
    error.value = clearProblem({ error: e instanceof Error ? e.message : 'Clear failed', unknown: true })
  } finally {
    loading.value = false
  }
}

function openDialog() {
  error.value = ''
  ratingsIndex.value = false
  open.value = true
}
</script>

<template>
  <Button variant="destructive-outline" :size="size" @click="openDialog">
    <Trash2 />
    Clear cache
  </Button>

  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="sm:max-w-sm" :show-close-button="!loading" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Clear cache</DialogTitle>
      </DialogHeader>
      <div class="space-y-4">
        <DialogDescription>
          This removes every cached poster, logo, backdrop, and episode — rendered
          images, raw downloads, and in-memory caches. Images are regenerated on the
          next request, so the first load of each title will be slower.
        </DialogDescription>
        <div class="flex gap-2.5">
          <Checkbox
            :id="id"
            v-model="ratingsIndex"
            class="-mt-0.5"
            :disabled="loading"
            :aria-describedby="`${id}-note`"
          />
          <div class="space-y-1">
            <Label :for="id">Also clear the ratings index</Label>
            <p :id="`${id}-note`" class="text-sm text-muted-foreground">
              It records which rating sources each title has. Without it, the server
              can't tell that an image made while a ratings provider is down lacks badges,
              and may keep serving it.
            </p>
          </div>
        </div>
        <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
        <div class="flex justify-end gap-2">
          <Button variant="outline" :disabled="loading" @click="open = false">Cancel</Button>
          <!-- Not `disabled` while it runs: with nothing left to focus, Tab would leave the dialog. -->
          <Button variant="destructive" class="aria-disabled:opacity-50" :aria-disabled="loading" @click="confirmClear">
            <Loader2 v-if="loading" class="animate-spin" />
            Clear cache
          </Button>
        </div>
      </div>
    </DialogContent>
  </Dialog>
</template>
