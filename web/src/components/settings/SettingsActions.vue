<script setup lang="ts">
import { Button } from '@/components/ui/button'

/** What a settings form exposes. Null until the form is there. */
defineProps<{
  form: { isDefault: boolean; saving: boolean; reset: () => Promise<void> } | null
}>()
</script>

<template>
  <template v-if="form">
    <p v-if="form.isDefault" class="text-sm whitespace-nowrap text-muted-foreground">Using defaults</p>
    <Button v-else variant="outline" :disabled="form.saving" @click="form.reset()">Reset to defaults</Button>
  </template>
</template>
