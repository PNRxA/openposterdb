<script setup lang="ts">
import { RefreshCw, Trash2, X } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'

defineProps<{ count: number }>()
const emit = defineEmits<{ clear: []; refetch: []; purge: [] }>()
</script>

<template>
  <!-- Phones: docked at the bottom, in place of the pagination. -->
  <div
    role="region"
    aria-label="Selection"
    data-testid="bulk-bar"
    class="z-10 flex items-center gap-2.5 bg-tint max-md:sticky max-md:bottom-0 max-md:order-last max-md:mt-auto max-md:h-16 max-md:bleed-x max-md:border-t max-md:border-primary max-md:px-4 md:sticky md:top-0 md:h-14 md:rounded-md md:pr-1.5 md:pl-3.5 lg:h-12"
  >
    <Button variant="ghost" size="icon" class="-ml-3 md:hidden" aria-label="Clear selection" @click="emit('clear')">
      <X />
    </Button>
    <p class="text-md font-[650] whitespace-nowrap text-primary tabular-nums" role="status">{{ count }} selected</p>
    <Button variant="link" class="px-1.5 font-medium max-md:hidden" @click="emit('clear')">Clear selection</Button>
    <div class="ml-auto flex gap-2.5">
      <Button variant="outline" size="sm" @click="emit('refetch')"><RefreshCw />Refetch</Button>
      <Button variant="destructive-outline" size="sm" @click="emit('purge')"><Trash2 />Purge</Button>
    </div>
  </div>
</template>
