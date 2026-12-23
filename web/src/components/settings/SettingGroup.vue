<script setup lang="ts">
defineProps<{ title: string }>()
</script>

<template>
  <section class="border-input pt-4 pb-2 not-first:border-t lg:pt-3.5">
    <h2 class="mb-0.5 text-base font-bold tracking-[-0.01em]">{{ title }}</h2>
    <div><slot /></div>
  </section>
</template>
