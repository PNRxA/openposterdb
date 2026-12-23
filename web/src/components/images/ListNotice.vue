<script setup lang="ts">
/** Centred message in place of a list: empty, no matches, or failed. */
defineProps<{ title: string }>()
</script>

<template>
  <div class="grid justify-items-center gap-1.5 border-t px-4 py-16 text-center">
    <p class="text-base font-[650]">{{ title }}</p>
    <p v-if="$slots.default" class="max-w-md text-md text-muted-foreground"><slot /></p>
    <div v-if="$slots.actions" class="mt-3 flex gap-2.5"><slot name="actions" /></div>
  </div>
</template>
