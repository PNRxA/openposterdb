<script setup lang="ts">
import { Skeleton } from '@/components/ui/skeleton'

/** Headline numbers, looking like those of the dashboard. */
defineProps<{
  figures: { key: string; label: string; value?: string; detail?: string }[]
  /** Values are still to come. */
  pending?: boolean
}>()
</script>

<template>
  <dl class="grid grid-cols-2 gap-y-3.5 border-y py-3 md:grid-cols-4 md:py-3.5">
    <div
      v-for="item in figures"
      :key="item.key"
      class="min-w-0 border-l pr-3 pl-4.5 max-md:odd:border-l-0 max-md:odd:pl-0 md:first:border-l-0 md:first:pl-0"
    >
      <dt class="text-sm text-muted-foreground">{{ item.label }}</dt>
      <dd :data-testid="`figure-${item.key}`">
        <Skeleton v-if="pending" class="my-1 h-6 w-20" />
        <template v-else>
          <span class="block text-[1.3125rem] leading-[1.3] font-[650] tracking-[-0.02em] md:text-2xl md:leading-[1.3]">{{ item.value }}</span>
          <span v-if="item.detail" class="block text-sm text-pretty text-muted-foreground">{{ item.detail }}</span>
        </template>
      </dd>
    </div>
  </dl>
</template>
