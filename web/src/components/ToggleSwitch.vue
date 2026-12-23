<script setup lang="ts">
import { SwitchRoot, SwitchThumb } from 'reka-ui'

defineProps<{ disabled?: boolean }>()

const model = defineModel<boolean>()
</script>

<template>
  <!-- Falls through: id (for a <label for>), aria-label, aria-labelledby, aria-describedby, data-testid. -->
  <SwitchRoot
    v-model="model"
    :disabled="disabled"
    data-slot="toggle-switch"
    class="group relative inline-flex h-7 w-12 shrink-0 items-center rounded-full border-[1.5px] border-control bg-background transition-colors after:absolute after:-inset-2.5 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-primary data-[state=checked]:bg-primary lg:h-5 lg:w-9 lg:after:-inset-1.5"
  >
    <SwitchThumb
      class="block size-5 translate-x-0.5 rounded-full bg-control transition-transform group-data-[state=checked]:translate-x-[calc(100%+2px)] group-data-[state=checked]:bg-primary-foreground lg:size-3.25 lg:group-data-[state=checked]:translate-x-4.25"
    />
  </SwitchRoot>
</template>
