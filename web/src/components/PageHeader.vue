<script setup lang="ts">
defineProps<{
  title: string
  /** Muted text after the title. Use the `detail` slot for anything richer. */
  detail?: string
  /** Drop the detail below 768px, where the actions need the room. */
  hideDetailOnPhone?: boolean
}>()
</script>

<template>
  <header data-slot="page-header" class="flex min-h-16 shrink-0 items-center gap-x-2.5 gap-y-1 md:min-h-18 lg:min-h-17">
    <h1 class="shrink-0 text-[1.3125rem] leading-tight font-bold tracking-[-0.02em] md:text-[1.4375rem]">
      {{ title }}
    </h1>
    <p
      v-if="detail || $slots.detail"
      class="min-w-0 truncate text-md text-muted-foreground"
      :class="hideDetailOnPhone && 'max-md:hidden'"
    >
      <slot name="detail">{{ detail }}</slot>
    </p>
    <div v-if="$slots.actions" class="ml-auto flex shrink-0 items-center gap-2 lg:gap-3">
      <slot name="actions" />
    </div>
  </header>
</template>
