<script setup lang="ts">
import { Button } from '@/components/ui/button'

defineProps<{ message: string; busy?: boolean }>()
defineEmits<{ retry: [] }>()
</script>

<template>
  <div role="alert" class="flex flex-wrap items-center gap-x-4 gap-y-3 py-5">
    <p class="text-md text-destructive">{{ message }}</p>
    <Button variant="outline" size="sm" :disabled="busy" @click="$emit('retry')">Try again</Button>
  </div>
</template>
