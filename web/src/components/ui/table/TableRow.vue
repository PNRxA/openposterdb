<script setup lang="ts">
import type { HTMLAttributes } from "vue"
import { cn } from "@/lib/utils"

const props = defineProps<{
  class?: HTMLAttributes["class"]
}>()
</script>

<template>
  <tr
    data-slot="table-row"
    :class="cn('border-b hover:bg-muted/60 data-[state=selected]:bg-tint-soft data-[state=selected]:[&>td:first-child]:shadow-[inset_2px_0_0_var(--primary)] transition-colors', props.class)"
  >
    <slot />
  </tr>
</template>
