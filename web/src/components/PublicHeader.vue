<script setup lang="ts">
import { computed, ref } from 'vue'
import { Menu } from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'

const props = withDefaults(
  defineProps<{
    primaryLabel?: string
    primaryTo?: string
    /** Turns the brand into the page's h1 with this line under it (the homepage). */
    tagline?: string
    /** Extra in-page links after GitHub, e.g. { label: 'Self-host', href: '#host' }. */
    links?: readonly { label: string; href: string }[]
  }>(),
  { primaryLabel: 'Sign in', primaryTo: '/login', links: () => [] },
)

const GITHUB_URL = 'https://github.com/PNRxA/openposterdb'

// With public pages disabled, signed-out visitors are sent from / and /docs
// back to the login page, so don't offer them links there.
const auth = useAuthStore()
const publicPages = computed(() => !auth.disablePublicPages || auth.isAuthenticated)
const collapses = computed(() => props.tagline !== undefined)

// Focus returns to the menu button when the menu closes, which would scroll
// back up from the section an in-page link just jumped to.
const jumped = ref(false)
function keepPlace(event: Event) {
  if (jumped.value) event.preventDefault()
  jumped.value = false
}
const linkClass = 'inline-flex min-h-11 items-center rounded-sm hover:text-primary lg:min-h-9'
</script>

<template>
  <header
    data-slot="public-header"
    class="gutters-public page-x flex shrink-0 items-center justify-between gap-x-6 border-b bg-background"
    :class="tagline === undefined ? 'min-h-15 md:min-h-16 lg:min-h-17' : 'min-h-24 py-3 wide:min-h-26'"
  >
    <div v-if="tagline !== undefined" class="min-w-0">
      <h1 class="text-xl leading-tight font-[750] tracking-[-0.025em] md:text-[1.5625rem] wide:text-[1.75rem]">OpenPosterDB</h1>
      <p class="mt-0.5 text-md text-muted-foreground wide:text-base">{{ tagline }}</p>
    </div>
    <component
      :is="publicPages ? 'router-link' : 'span'"
      v-else
      :to="publicPages ? '/' : undefined"
      class="inline-flex min-h-11 items-center gap-2 text-[1.0625rem] font-bold tracking-[-0.02em] whitespace-nowrap"
    >
      <slot name="brand-icon" />
      OpenPosterDB
    </component>

    <!-- `nav` replaces the default links, e.g. "Back to home" or "Sign out". -->
    <div v-if="$slots.nav" class="flex items-center gap-4.5 text-md font-[550] whitespace-nowrap md:gap-6.5">
      <slot name="nav" />
    </div>
    <template v-else>
      <nav
        aria-label="Site"
        class="items-center gap-4 text-md font-[550] whitespace-nowrap md:gap-6.5"
        :class="collapses ? 'hidden md:flex' : 'flex'"
      >
        <router-link v-if="publicPages" to="/docs" :class="linkClass">API docs</router-link>
        <a :href="GITHUB_URL" target="_blank" rel="noopener noreferrer" :class="[linkClass, !collapses && 'max-[22.5rem]:hidden']">GitHub</a>
        <a v-for="link in links" :key="link.href" :href="link.href" :class="[linkClass, 'max-lg:hidden']">{{ link.label }}</a>
        <Button as-child variant="outline">
          <router-link :to="primaryTo">{{ primaryLabel }}</router-link>
        </Button>
      </nav>
      <DropdownMenu v-if="collapses">
        <DropdownMenuTrigger as-child>
          <Button variant="ghost" size="icon" class="-mr-2.5 self-start md:hidden" aria-label="Menu">
            <Menu class="size-5.5" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent class="md:hidden" @close-auto-focus="keepPlace">
          <DropdownMenuItem as-child>
            <router-link :to="primaryTo">{{ primaryLabel }}</router-link>
          </DropdownMenuItem>
          <DropdownMenuItem v-if="publicPages" as-child>
            <router-link to="/docs">API docs</router-link>
          </DropdownMenuItem>
          <DropdownMenuItem as-child>
            <a :href="GITHUB_URL" target="_blank" rel="noopener noreferrer">GitHub</a>
          </DropdownMenuItem>
          <DropdownMenuItem v-for="link in links" :key="link.href" as-child @select="jumped = true">
            <a :href="link.href">{{ link.label }}</a>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </template>
  </header>
</template>
