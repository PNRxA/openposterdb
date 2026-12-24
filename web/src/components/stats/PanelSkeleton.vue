<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

defineProps<{ rows?: number }>()
</script>

<template>
  <div class="border-t pt-3.5">
    <Skeleton class="mb-4 h-5 w-40" />
    <div v-if="rows" class="grid gap-3.5">
      <Skeleton v-for="i in rows" :key="i" class="h-7 w-full" />
    </div>
    <Skeleton v-else class="h-52 w-full" />
  </div>
</template>
