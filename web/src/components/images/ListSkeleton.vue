<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'
import type { ImageKind } from '@/lib/cacheKey'
import { KINDS } from './kinds'
import type { ListViewMode } from './useImageListState'

defineProps<{ kind: ImageKind; view: ListViewMode }>()
</script>

<template>
  <div role="status">
    <span class="sr-only">Loading {{ KINDS[kind].plural }}</span>
    <div
      v-if="view === 'grid'"
      class="grid grid-cols-2 gap-x-3.5 gap-y-4 md:gap-4"
      :class="KINDS[kind].wide ? 'md:grid-cols-3 xl:grid-cols-4' : 'md:grid-cols-4 xl:grid-cols-6'"
    >
      <div v-for="i in 12" :key="i">
        <Skeleton class="w-full" :class="KINDS[kind].wide ? 'aspect-video' : 'aspect-2/3'" />
        <Skeleton class="mt-2.5 h-4 w-3/5" />
      </div>
    </div>
    <div v-else class="border-t">
      <div v-for="i in 6" :key="i" class="flex items-center gap-4.5 border-b py-2.5">
        <Skeleton :class="KINDS[kind].wide ? 'aspect-video w-32 xl:w-37.25' : 'aspect-2/3 w-14'" />
        <Skeleton class="h-4 w-24" />
        <Skeleton class="h-4 w-56 max-md:hidden" />
      </div>
    </div>
  </div>
</template>
