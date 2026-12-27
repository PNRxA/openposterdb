<script setup lang="ts">
import { computed, onMounted, type Component } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  BookOpen,
  ChartColumn,
  Clapperboard,
  Image,
  KeyRound,
  LayoutDashboard,
  LogOut,
  Monitor,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  Stamp,
} from 'lucide-vue-next'
import { version } from '../../package.json'
import { useAuthStore } from '@/stores/auth'
import { useAdminStats } from '@/lib/useAdminStats'
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarRail,
  SidebarSeparator,
  useSidebar,
} from '@/components/ui/sidebar'

interface NavItem {
  title: string
  icon: Component
  to: string
  count?: number
}

const route = useRoute()
const router = useRouter()
const auth = useAuthStore()
const { state, isTablet, openMobile, setOpenMobile, toggleSidebar } = useSidebar()
const { data: stats } = useAdminStats()

// The docs link depends on the server status, which the router only fetches on
// some routes. The store caches it, so this is at most one request.
onMounted(() => {
  auth.checkSetupRequired().catch(() => {})
})

const toggleLabel = computed(() => (state.value === 'collapsed' ? 'Expand sidebar' : 'Collapse sidebar'))

const groups = computed<NavItem[][]>(() => [
  [
    { title: 'Dashboard', icon: LayoutDashboard, to: '/admin' },
    { title: 'Stats', icon: ChartColumn, to: '/admin/stats' },
  ],
  [
    { title: 'Posters', icon: Image, to: '/admin/posters', count: stats.value?.total_posters },
    { title: 'Logos', icon: Stamp, to: '/admin/logos', count: stats.value?.total_logos },
    { title: 'Backdrops', icon: Monitor, to: '/admin/backdrops', count: stats.value?.total_backdrops },
    { title: 'Episodes', icon: Clapperboard, to: '/admin/episodes', count: stats.value?.total_episodes },
  ],
  [
    { title: 'API keys', icon: KeyRound, to: '/admin/keys', count: stats.value?.total_api_keys },
    { title: 'Settings', icon: Settings, to: '/admin/settings' },
  ],
])

function onNavigate() {
  setOpenMobile(false)
}

function handleLogout() {
  setOpenMobile(false)
  auth.logout()
  router.push('/login')
}
/** Also on the pages below it. */
const isActive = (path: string) => route.path === path || (path !== '/admin' && route.path.startsWith(`${path}/`))
</script>

<template>
  <Sidebar v-slot="{ collapsed, sheet }" collapsible="icon" mobile-side="right">
    <SidebarHeader
      class="justify-center p-0"
      :class="sheet ? 'h-14 px-4' : 'h-18 px-2.5 lg:h-17 lg:px-3 wide:px-4'"
    >
      <router-link
        to="/admin"
        class="flex min-h-11 items-center rounded-md lg:min-h-9"
        :class="collapsed ? 'justify-center' : sheet ? 'gap-2.5' : 'justify-between gap-2.5 px-2.5'"
        @click="onNavigate"
      >
        <img v-if="collapsed" src="/apple-touch-icon.png" alt="OpenPosterDB" class="size-9 rounded-md">
        <template v-else>
          <span class="text-[1.0625rem] font-bold tracking-[-0.02em] whitespace-nowrap text-foreground">OpenPosterDB</span>
          <span class="text-xs whitespace-nowrap text-muted-foreground">v{{ version }}</span>
        </template>
      </router-link>
    </SidebarHeader>

    <SidebarContent class="gap-0 px-2.5 py-1 group-data-[collapsible=icon]:overflow-y-auto lg:px-3 wide:px-4">
      <nav aria-label="Main">
        <template v-for="(group, i) in groups" :key="i">
          <SidebarSeparator v-if="i > 0" class="mx-2.5 my-2.25 group-data-[collapsible=icon]:mx-1.5" />
          <SidebarMenu class="gap-0.5">
            <SidebarMenuItem v-for="item in group" :key="item.to">
              <SidebarMenuButton as-child :is-active="isActive(item.to)" :tooltip="item.title">
                <router-link
                  :to="item.to"
                  :aria-current="route.path === item.to ? 'page' : isActive(item.to) ? 'true' : undefined"
                  @click="onNavigate"
                >
                  <component :is="item.icon" aria-hidden="true" />
                  <span :class="collapsed && 'sr-only'">{{ item.title }}</span>
                  <span
                    v-if="item.count !== undefined && !collapsed"
                    class="ml-auto pl-2 text-xs text-muted-foreground tabular-nums"
                    data-testid="nav-count"
                  >{{ item.count.toLocaleString() }}</span>
                </router-link>
              </SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </template>
      </nav>
    </SidebarContent>

    <SidebarFooter class="px-2.5 pt-2 pb-3.5 lg:px-3 wide:px-4 wide:pb-4.5">
      <SidebarMenu class="gap-0.5">
        <!-- Signed-out visitors can't reach the docs then, so link them from here. -->
        <SidebarMenuItem v-if="auth.disablePublicPages">
          <SidebarMenuButton as-child tooltip="API docs">
            <router-link to="/docs" @click="onNavigate">
              <BookOpen aria-hidden="true" />
              <span :class="collapsed && 'sr-only'">API docs</span>
            </router-link>
          </SidebarMenuButton>
        </SidebarMenuItem>
        <SidebarMenuItem>
          <SidebarMenuButton tooltip="Sign out" @click="handleLogout">
            <LogOut aria-hidden="true" />
            <span :class="collapsed && 'sr-only'">Sign out</span>
          </SidebarMenuButton>
        </SidebarMenuItem>
        <!-- Tablets expand into a sheet, which has its own close button. -->
        <SidebarMenuItem v-if="!sheet">
          <SidebarMenuButton
            class="text-muted-foreground"
            :tooltip="toggleLabel"
            data-testid="sidebar-toggle"
            data-sidebar-trigger
            :aria-haspopup="isTablet ? 'dialog' : undefined"
            :aria-expanded="isTablet ? openMobile : undefined"
            @click="toggleSidebar"
          >
            <component :is="collapsed ? PanelLeftOpen : PanelLeftClose" aria-hidden="true" />
            <span :class="collapsed && 'sr-only'">{{ toggleLabel }}</span>
          </SidebarMenuButton>
        </SidebarMenuItem>
      </SidebarMenu>
    </SidebarFooter>
    <SidebarRail v-if="!isTablet" />
  </Sidebar>
</template>
