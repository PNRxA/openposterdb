<script setup lang="ts">
import { Button } from '@/components/ui/button'

/** A refresh failed, but the figures of an earlier one are still up. */
defineProps<{ busy: boolean }>()
defineEmits<{ retry: [] }>()
</script>

<template>
  <div role="alert" class="mb-3 flex items-center gap-3 rounded-md border border-destructive/40 px-3.5 py-1.5 text-sm">
    Could not refresh. These figures may be out of date.
    <Button variant="outline" size="sm" class="ml-auto" :disabled="busy" @click="$emit('retry')">Try again</Button>
  </div>
</template>
