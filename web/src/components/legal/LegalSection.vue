<script setup lang="ts">
defineProps<{ heading: string }>();
</script>

<template>
  <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
    <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">{{ heading }}</h2>
    <div class="max-w-[66ch] space-y-3 text-base leading-relaxed text-pretty text-foreground-soft md:text-[1.0625rem]">
      <slot />
    </div>
  </section>
</template>
