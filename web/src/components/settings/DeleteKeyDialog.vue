<script setup lang="ts">
import { ref } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { keysApi, type ApiKey } from '@/lib/api'

/** Mount it to ask. */
const props = defineProps<{ apiKey: ApiKey }>()
const emit = defineEmits<{ close: []; deleted: [id: number] }>()

const loading = ref(false)
const error = ref('')

async function remove() {
  loading.value = true
  error.value = ''
  try {
    const res = await keysApi.delete(props.apiKey.id)
    if (res.ok) return emit('deleted', props.apiKey.id)
    const data = await res.json().catch(() => null)
    error.value = data?.error || 'Failed to delete key'
  } catch {
    error.value = 'Failed to delete key'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <!-- Stays while deleting: closing would lose the result. -->
  <Dialog open @update:open="(open: boolean) => !open && !loading && emit('close')">
    <DialogContent class="sm:max-w-sm" :show-close-button="!loading">
      <DialogHeader>
        <DialogTitle class="pr-8 wrap-anywhere">Delete {{ apiKey.name }}?</DialogTitle>
        <DialogDescription>Any services using this API key will stop working.</DialogDescription>
      </DialogHeader>
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <div class="flex justify-end gap-2">
        <Button variant="outline" :disabled="loading" @click="emit('close')">Cancel</Button>
        <Button variant="destructive" :disabled="loading" @click="remove">
          <Loader2 v-if="loading" class="animate-spin" />
          Delete key
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
