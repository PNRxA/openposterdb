<script setup lang="ts">
import { version } from '../../package.json'
import { ref, onMounted, nextTick, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ArrowLeft } from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import BlurImage from '@/components/BlurImage.vue'
import FreeApiKeyCard from '@/components/FreeApiKeyCard.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import AuthLayout from '@/components/landing/AuthLayout.vue'
import { EXAMPLE_TITLES } from '@/components/landing/examples'

const auth = useAuthStore()
const router = useRouter()

const mode = ref<'admin' | 'apikey'>('admin')
const username = ref('')
const password = ref('')
const apiKeyInput = ref('')
const error = ref('')
/** Whether what was entered is wrong, rather than something else. */
const refused = ref(false)
const loading = ref(false)
const checking = ref(true)

const MODES = [
  { value: 'admin', label: 'Admin' },
  { value: 'apikey', label: 'API key' },
] as const

/** Put the cursor on what has to be typed again, with the old text selected. */
async function focusSecret() {
  await nextTick()
  const field = document.getElementById(mode.value === 'admin' ? 'password' : 'apikey') as HTMLInputElement | null
  field?.focus()
  field?.select()
}

onMounted(async () => {
  try {
    const needsSetup = await auth.checkSetupRequired()
    if (needsSetup) {
      router.replace('/setup')
      return
    }
  } catch {
    // API unreachable — stay on login
  }
  checking.value = false
})

async function handleLogin() {
  error.value = ''
  refused.value = false
  loading.value = true
  try {
    if (mode.value === 'admin') {
      const ok = await auth.login(username.value, password.value)
      if (ok) {
        router.push('/admin')
      } else {
        error.value = 'Invalid username or password'
        refused.value = true
      }
    } else {
      const ok = await auth.loginWithApiKey(apiKeyInput.value)
      if (ok) {
        router.push('/key-settings')
      } else {
        error.value = 'Invalid API key'
        refused.value = true
      }
    }
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Login failed'
  } finally {
    loading.value = false
  }
  if (error.value) await focusSecret()
}

watch(mode, () => {
  error.value = ''
})
</script>

<template>
  <AuthLayout v-if="!checking">
    <template #header>
      <span class="inline-flex items-center gap-2 text-[1.0625rem] font-bold tracking-[-0.02em]">
        OpenPosterDB
        <span class="text-xs font-normal tracking-normal text-muted-foreground">v{{ version }}</span>
      </span>
      <router-link v-if="!auth.disablePublicPages" to="/" class="inline-flex min-h-11 items-center gap-2 font-[550] hover:text-primary">
        <ArrowLeft class="size-4.25" aria-hidden="true" />
        Back to home
      </router-link>
    </template>

    <h1 class="text-[1.625rem] leading-tight font-bold tracking-[-0.025em] md:text-[2rem]">Sign in</h1>
    <SegmentedControl
      v-model="mode"
      :options="MODES"
      full-width
      :disabled="loading"
      aria-label="Sign in as"
      data-testid="login-mode"
      class="mt-3.5 md:mt-5.5 lg:h-10"
    />

    <form class="mt-4 grid gap-3 md:mt-6 md:gap-4.5" :aria-busy="loading" @submit.prevent="handleLogin">
      <template v-if="mode === 'admin'">
        <div class="grid gap-1.75">
          <Label for="username" class="text-md font-semibold">Username</Label>
          <Input
            id="username"
            v-model="username"
            name="username"
            type="text"
            autocomplete="username"
            autocapitalize="none"
            spellcheck="false"
            required
            :aria-invalid="(!!error && refused) || undefined"
            :aria-describedby="error ? 'login-error' : undefined"
            class="lg:h-10.5 lg:text-base"
          />
        </div>
        <div class="grid gap-1.75">
          <Label for="password" class="text-md font-semibold">Password</Label>
          <Input
            id="password"
            v-model="password"
            name="password"
            type="password"
            autocomplete="current-password"
            required
            :aria-invalid="(!!error && refused) || undefined"
            :aria-describedby="error ? 'login-error' : undefined"
            class="lg:h-10.5 lg:text-base"
          />
        </div>
      </template>

      <div v-else class="grid gap-1.75">
        <Label for="apikey" class="text-md font-semibold">API key</Label>
        <Input
          id="apikey"
          v-model="apiKeyInput"
          type="password"
          autocomplete="off"
          required
          :aria-invalid="(!!error && refused) || undefined"
          :aria-describedby="error ? 'login-error' : undefined"
          class="font-mono lg:h-10.5 lg:text-md"
        />
      </div>

      <p v-if="error" id="login-error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <Button type="submit" size="lg" class="mt-1 w-full" :disabled="loading">
        {{ loading ? 'Signing in...' : 'Sign in' }}
      </Button>
    </form>

    <FreeApiKeyCard v-if="auth.freeApiKeyEnabled" class="mt-5 border-t pt-4.5 md:mt-9 md:pt-6" />

    <template #art>
      <div class="wall">
        <BlurImage
          v-for="t in EXAMPLE_TITLES"
          :key="t.slug"
          :src="`/examples/${t.slug}.webp`"
          :alt="`${t.title} poster with rating badges`"
          :width="580"
          :height="870"
          class="rounded-sm"
        />
      </div>
    </template>
  </AuthLayout>
</template>

<style scoped>
/* Shows as many posters as fit each layout: 3 on phones, then 2, 3 or 4 columns. */
.wall {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: inherit;
}
.wall > :nth-child(n + 4) { display: none; }

@media (width >= 48rem) {
  .wall {
    justify-content: center;
    grid-template-columns: repeat(2, min(100% / 2 - 0.5rem, (100svh - 5.5rem) / 4.5));
  }
  .wall > :nth-child(n) { display: block; }
  .wall > :nth-child(n + 7) { display: none; }
}
@media (width >= 64rem) {
  .wall { grid-template-columns: repeat(3, min(100% / 3 - 0.875rem, (100svh - 6.25rem) / 3)); }
}
@media (width >= 106.25rem) {
  .wall { grid-template-columns: repeat(4, min(100% / 4 - 1rem, (100svh - 6.25rem) / 3)); }
  .wall > :nth-child(n) { display: block; }
}
</style>
