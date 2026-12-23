<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { ApiReference } from '@scalar/api-reference'
import '@scalar/api-reference/style.css'
import { ArrowLeft, Loader2 } from 'lucide-vue-next'
import PublicHeader from '@/components/PublicHeader.vue'
import { Button } from '@/components/ui/button'
import { DOCS_URL } from '@/components/landing/server'
import { useAuthStore } from '@/stores/auth'
import scalarTheme from '@/assets/scalar-theme.css?inline'

const auth = useAuthStore()
const topbar = ref<HTMLElement>()
const headerHeight = ref('0px')
const spec = ref<unknown>(null)
const failed = ref(false)

// Scalar sizes its sticky parts from the header's height, which differs per breakpoint.
function measure() {
  if (topbar.value) headerHeight.value = `${topbar.value.offsetHeight}px`
}

async function load() {
  failed.value = false
  const headers: Record<string, string> = {}
  const token = auth.token ?? auth.apiKeyToken
  if (token) headers['Authorization'] = `Bearer ${token}`
  try {
    const res = await fetch('/api/openapi.json', { headers })
    if (!res.ok) throw new Error(String(res.status))
    spec.value = await res.json()
  } catch {
    failed.value = true
  }
}

onMounted(() => {
  measure()
  window.addEventListener('resize', measure)
  load()
})
onBeforeUnmount(() => window.removeEventListener('resize', measure))
</script>

<template>
  <div class="docs-page" :style="{ '--topbar-height': headerHeight }">
    <div ref="topbar" class="sticky top-0 z-100">
      <PublicHeader>
        <template #brand-icon><ArrowLeft class="size-4.25" aria-hidden="true" /></template>
        <template #nav><span class="font-normal text-muted-foreground">API reference</span></template>
      </PublicHeader>
    </div>
    <ApiReference
      v-if="spec"
      :configuration="{
        content: spec,
        theme: 'none',
        customCss: scalarTheme,
        withDefaultFonts: false,
        hideClientButton: true,
        showDeveloperTools: 'never',
        mcp: { disabled: true },
        agent: { disabled: true },
        forceDarkModeState: 'light',
        hideDarkModeToggle: true,
        defaultOpenAllTags: true,
      }"
    />
    <main v-else class="grid min-h-[60svh] place-content-center justify-items-center gap-4 px-4 text-center">
      <div v-if="failed" role="alert" class="grid justify-items-center gap-4">
        <div>
          <h1 class="text-xl font-bold tracking-[-0.02em]">The API reference didn't load</h1>
          <p class="mt-1.5 text-muted-foreground">
            Try again, or read the
            <a :href="`${DOCS_URL}/api.md`" target="_blank" rel="noopener noreferrer" class="font-[550] text-primary underline underline-offset-3">API docs on GitHub</a>.
          </p>
        </div>
        <Button @click="load">Try again</Button>
      </div>
      <p v-else role="status" class="flex items-center gap-2.5 text-muted-foreground">
        <Loader2 class="size-5 animate-spin" aria-hidden="true" />
        Loading the API reference
      </p>
    </main>
  </div>
</template>

<style scoped>
.docs-page :deep(.scalar-app) {
  --scalar-custom-header-height: var(--topbar-height);
}
</style>
