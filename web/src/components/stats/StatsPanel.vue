<script setup lang="ts">
import { useId } from 'vue'

/** One titled figure or list of the stats page. */
defineProps<{ title: string; note?: string }>()
const id = useId()
</script>

<template>
  <div role="group" :aria-labelledby="id" class="min-w-0 border-t pt-3.5">
    <div class="mb-3 flex items-start gap-3">
      <div class="min-w-0">
        <h3 :id="id" class="text-md font-[650]">{{ title }}</h3>
        <p v-if="note" class="text-sm text-pretty text-muted-foreground">{{ note }}</p>
      </div>
      <div v-if="$slots.actions" class="ml-auto shrink-0"><slot name="actions" /></div>
    </div>
    <slot />
  </div>
</template>
