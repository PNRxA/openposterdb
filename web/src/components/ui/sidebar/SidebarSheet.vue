<script setup lang="ts">
import { computed } from "vue"
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from '@/components/ui/sheet'
import { provideSidebarContext, SIDEBAR_WIDTH_MOBILE, useSidebar } from "./utils"

defineProps<{
  side: "left" | "right"
}>()

const emit = defineEmits<{
  closeAutoFocus: [event: Event]
}>()

const sidebar = useSidebar()
const { openMobile, setOpenMobile } = sidebar

// The sheet always holds the full sidebar, also over a collapsed rail.
provideSidebarContext({ ...sidebar, state: computed(() => "expanded" as const) })
</script>

<template>
  <Sheet :open="openMobile" @update:open="setOpenMobile">
    <SheetContent
      data-sidebar="sidebar"
      data-slot="sidebar"
      data-mobile="true"
      :side="side"
      class="bg-sidebar text-sidebar-foreground w-(--sidebar-width) p-0"
      :style="{
        '--sidebar-width': SIDEBAR_WIDTH_MOBILE,
      }"
      @close-auto-focus="emit('closeAutoFocus', $event)"
    >
      <SheetHeader class="sr-only">
        <SheetTitle>Menu</SheetTitle>
        <SheetDescription>Pages and account</SheetDescription>
      </SheetHeader>
      <div class="flex h-full w-full flex-col">
        <slot />
      </div>
    </SheetContent>
  </Sheet>
</template>
