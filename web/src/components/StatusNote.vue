<script setup lang="ts">
import { Check, CircleAlert, Loader2 } from 'lucide-vue-next'

withDefaults(
  defineProps<{
    status: 'idle' | 'saving' | 'saved' | 'error'
    /** Shown for `error`. */
    error?: string
  }>(),
  { error: 'Failed to save' },
)
</script>

<template>
  <!-- Always mounted, so screen readers announce each change. -->
  <p
    role="status"
    data-slot="status-note"
    :data-status="status"
    class="inline-flex min-h-5 items-center gap-1.5 text-sm text-muted-foreground data-[status=error]:text-destructive"
  >
    <template v-if="status === 'saving'">
      <Loader2 class="size-4 shrink-0 animate-spin" aria-hidden="true" />Saving...
    </template>
    <template v-else-if="status === 'saved'">
      <Check class="size-4 shrink-0 text-success" aria-hidden="true" />Saved
    </template>
    <template v-else-if="status === 'error'">
      <CircleAlert class="size-4 shrink-0" aria-hidden="true" />{{ error }}
    </template>
  </p>
</template>
