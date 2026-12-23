<script setup lang="ts">
import { useRoute } from 'vue-router'
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar'
import AppSidebar from '@/components/AppSidebar.vue'
import AppTopBar from '@/components/AppTopBar.vue'

/**
 * Admin shell. Each page renders its own <PageHeader> first; the page scrolls
 * with the document. This layout applies the page gutters and bottom space. A
 * route with `meta: { fullBleed: true }` gets neither and pads itself with the
 * `page-x` utility.
 */
const route = useRoute()
</script>

<template>
  <SidebarProvider>
    <AppSidebar />
    <div class="flex min-w-0 flex-1 flex-col">
      <AppTopBar />
      <SidebarInset :class="!route.meta.fullBleed && 'page-x pb-8'">
        <RouterView />
      </SidebarInset>
    </div>
  </SidebarProvider>
</template>
