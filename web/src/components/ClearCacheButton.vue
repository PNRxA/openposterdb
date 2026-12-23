<script setup lang="ts">
import { ref } from 'vue'
import { Trash2, Loader2 } from 'lucide-vue-next'
import { adminApi } from '@/lib/api'
import { clearProblem, problemOf } from '@/components/images/operations'
import { CDN_KEEPS_COPIES } from '@/components/images/rows'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'

withDefaults(defineProps<{ size?: 'sm' | 'default' }>(), { size: 'default' })
const emit = defineEmits<{ cleared: [message: string] }>()

const open = ref(false)
const loading = ref(false)
const error = ref('')

async function confirmClear() {
  loading.value = true
  error.value = ''

  try {
    const res = await adminApi.purgeAll()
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
  open.value = true
}
</script>

<template>
  <Button variant="destructive-outline" :size="size" @click="openDialog">
    <Trash2 />
    Clear cache
  </Button>

  <Dialog :open="open" @update:open="(v: boolean) => { if (!v) open = false }">
    <DialogContent class="max-w-sm">
      <DialogHeader>
        <DialogTitle>Clear cache</DialogTitle>
      </DialogHeader>
      <div class="space-y-4">
        <p class="text-md text-muted-foreground">
          This removes every cached poster, logo, backdrop, and episode — rendered
          images, raw downloads, and in-memory caches. Images are regenerated on the
          next request, so the first load of each title will be slower.
        </p>
        <p v-if="error" class="text-sm text-destructive">{{ error }}</p>
        <div class="flex justify-end gap-2">
          <Button variant="outline" :disabled="loading" @click="open = false">Cancel</Button>
          <Button variant="destructive" :disabled="loading" @click="confirmClear">
            <Loader2 v-if="loading" class="animate-spin" />
            Clear cache
          </Button>
        </div>
      </div>
    </DialogContent>
  </Dialog>
</template>
