<script setup lang="ts">
defineProps<{
  /** Prefix of the ids: `{id}-label`, `{id}-description`. The control itself takes `id`. */
  id: string
  label: string
  description?: string
  /** The control is a group, which a <label for> cannot name; it uses aria-labelledby. */
  group?: boolean
  /** Put the control on its own line below this width. */
  stack?: 'phone' | 'touch'
}>()
</script>

<template>
  <div
    class="flex min-h-13 items-center justify-between gap-x-6 gap-y-2.5 py-3 not-first:border-t lg:py-1.75 wide:min-h-16"
    :class="{
      'max-md:flex-col max-md:items-start': stack === 'phone',
      'max-lg:flex-col max-lg:items-stretch': stack === 'touch',
    }"
  >
    <div class="min-w-0">
      <component
        :is="group ? 'span' : 'label'"
        :id="`${id}-label`"
        :for="group ? undefined : id"
        class="block text-md leading-tight font-semibold"
      >{{ label }}</component>
      <p v-if="description" :id="`${id}-description`" class="mt-0.5 text-xs leading-snug text-pretty text-muted-foreground">
        {{ description }}
      </p>
    </div>
    <slot />
  </div>
</template>
