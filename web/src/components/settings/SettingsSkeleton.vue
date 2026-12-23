<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'
</script>

<template>
  <div class="page-x flex-1 space-y-6 border-t pt-5" role="status">
    <span class="sr-only">Loading settings...</span>
    <div v-for="row in 6" :key="row" class="flex items-center justify-between gap-6">
      <div class="space-y-2">
        <Skeleton class="h-4 w-32" />
        <Skeleton class="h-3 w-48" />
      </div>
      <Skeleton class="h-9 w-28" />
    </div>
  </div>
</template>
