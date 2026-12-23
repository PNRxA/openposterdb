<script setup lang="ts">
import { Menu } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { useSidebar } from '@/components/ui/sidebar'

const { isMobile, openMobile, setOpenMobile } = useSidebar()
</script>

<template>
  <!-- Below 768px the sidebar is a sheet, opened from here. -->
  <header
    v-if="isMobile"
    class="page-x flex h-14 shrink-0 items-center justify-between border-b border-sidebar-border bg-sidebar"
  >
    <router-link to="/admin" class="inline-flex min-h-11 items-center text-[1.0625rem] font-bold tracking-[-0.02em]">
      OpenPosterDB
    </router-link>
    <Button
      variant="ghost"
      size="icon"
      class="-mr-2.5"
      aria-label="Open menu"
      aria-haspopup="dialog"
      :aria-expanded="openMobile"
      @click="setOpenMobile(true)"
    >
      <Menu class="size-5.5" />
    </Button>
  </header>
</template>
