<script setup lang="ts">
import type { BulkFailure } from './useBulkRun'

defineProps<{
  verb: string
  running: boolean
  finished: number
  total: number
  failures: BulkFailure[]
}>()
</script>

<template>
  <div class="grid gap-3">
    <div v-if="running" class="grid gap-2">
      <p role="status" class="text-sm tabular-nums">{{ verb }} {{ finished }} of {{ total }} done</p>
      <div
        role="progressbar"
        :aria-label="verb"
        :aria-valuenow="finished"
        aria-valuemin="0"
        :aria-valuemax="total"
        class="h-1.5 overflow-hidden rounded-full bg-border"
      >
        <div class="h-full bg-primary transition-[width]" :style="{ width: `${(finished / total) * 100}%` }" />
      </div>
    </div>
    <ul v-if="failures.length" class="max-h-60 divide-y overflow-y-auto rounded-md border" data-testid="bulk-failures">
      <li v-for="failure in failures" :key="failure.id" class="px-3 py-2">
        <p class="font-mono text-xs font-[550] break-all">{{ failure.id }}</p>
        <p class="text-sm text-destructive wrap-anywhere">{{ failure.message }}</p>
      </li>
    </ul>
  </div>
</template>
