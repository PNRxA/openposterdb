<script setup lang="ts">
defineProps<{ title: string; description: string }>()
</script>

<template>
  <section
    class="grid gap-x-14 gap-y-2 border-b py-5 md:gap-y-4 md:py-7 lg:grid-cols-[18.75rem_minmax(0,42.5rem)] wide:grid-cols-[23.75rem_minmax(0,47.5rem)] wide:gap-x-20 wide:py-9"
  >
    <div>
      <h2 class="text-[1.0625rem] font-bold tracking-[-0.01em]">{{ title }}</h2>
      <p class="mt-1.5 text-pretty text-muted-foreground">{{ description }}</p>
    </div>
    <div class="lg:-mt-3.5"><slot /></div>
  </section>
</template>
