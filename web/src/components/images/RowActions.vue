<script setup lang="ts">
import { EllipsisVertical, Eye, RefreshCw, Trash2 } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import type { ImageKind } from '@/lib/cacheKey'
import type { ImageRow } from './rows'
import { useMenuAction } from './useMenuAction'

defineProps<{
  kind: ImageKind
  row: ImageRow
  /** Always use the menu, at every width. */
  menuOnly?: boolean
}>()
const emit = defineEmits<{ view: []; refetch: []; purge: [] }>()

const { choose, onClosed } = useMenuAction()
</script>

<template>
  <div v-if="!menuOnly" class="hidden justify-end gap-0.5 text-muted-foreground xl:flex">
    <Button variant="ghost" size="icon-sm" :aria-label="`View ${kind}`" :title="`View ${kind}`" @click="emit('view')">
      <Eye />
    </Button>
    <Button variant="ghost" size="icon-sm" :aria-label="`Refetch ${kind}`" :title="`Refetch ${kind}`" @click="emit('refetch')">
      <RefreshCw />
    </Button>
    <Button
      variant="ghost"
      size="icon-sm"
      class="hover:text-destructive"
      :aria-label="`Purge ${kind}`"
      :title="`Purge cached ${kind}`"
      @click="emit('purge')"
    >
      <Trash2 />
    </Button>
  </div>
  <DropdownMenu :modal="false">
    <DropdownMenuTrigger as-child>
      <Button
        :variant="menuOnly ? 'outline' : 'ghost'"
        size="icon"
        :class="!menuOnly && 'xl:hidden'"
        :aria-label="`Actions for ${row.titleId}`"
      >
        <EllipsisVertical />
      </Button>
    </DropdownMenuTrigger>
    <DropdownMenuContent @close-auto-focus="onClosed">
      <DropdownMenuItem @select="choose(() => emit('view'))"><Eye />View</DropdownMenuItem>
      <DropdownMenuItem @select="choose(() => emit('refetch'))"><RefreshCw />Refetch</DropdownMenuItem>
      <DropdownMenuItem variant="destructive" @select="choose(() => emit('purge'))"><Trash2 />Purge</DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
