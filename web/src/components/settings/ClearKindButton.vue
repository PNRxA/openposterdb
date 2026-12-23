<script setup lang="ts">
import { ref } from 'vue'
import { Loader2, Trash2 } from 'lucide-vue-next'
import { adminApi } from '@/lib/api'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { ImageKind } from './model'

/** Clears every cached image of one type, after asking. */
const props = defineProps<{ kind: ImageKind }>()
const emit = defineEmits<{ cleared: [message: string] }>()

const CLEAR = {
  poster: () => adminApi.clearPosters(),
  logo: () => adminApi.clearLogos(),
  backdrop: () => adminApi.clearBackdrops(),
  episode: () => adminApi.clearEpisodes(),
}

const open = ref(false)
const loading = ref(false)
const error = ref('')

function ask() {
  error.value = ''
  open.value = true
}

async function clear() {
  loading.value = true
  error.value = ''
  try {
    const res = await CLEAR[props.kind]()
    const body = await res.json().catch(() => null)
    if (!res.ok) {
      error.value = body?.error || `Error ${res.status}`
      return
    }
    const n = body?.meta_deleted ?? 0
    open.value = false
    emit('cleared', `Cleared ${n} cached ${props.kind}${n === 1 ? '' : 's'}.`)
  } catch {
    error.value = 'Clear failed'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <Button variant="destructive-outline" @click="ask">
    <Trash2 />
    Clear {{ kind }}s
  </Button>

  <Dialog v-model:open="open">
    <DialogContent class="sm:max-w-sm">
      <DialogHeader>
        <DialogTitle>Clear {{ kind }}s</DialogTitle>
        <DialogDescription>
          This removes every cached {{ kind }}. They are made again on the next request, so the first
          load of each title will be slower.
        </DialogDescription>
      </DialogHeader>
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <div class="flex justify-end gap-2">
        <Button variant="outline" :disabled="loading" @click="open = false">Cancel</Button>
        <Button variant="destructive" :disabled="loading" @click="clear">
          <Loader2 v-if="loading" class="animate-spin" />
          Clear {{ kind }}s
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
