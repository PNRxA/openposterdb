<script setup lang="ts">
import { nextTick, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import BlurImage from '@/components/BlurImage.vue'
import AuthLayout from '@/components/landing/AuthLayout.vue'

const auth = useAuthStore()
const router = useRouter()

const username = ref('')
const password = ref('')
const confirmPassword = ref('')
const error = ref('')
const errorField = ref<'password' | 'confirm-password' | null>(null)
const loading = ref(false)

/** Say what is wrong and put the cursor on the field to fix, if it is one. */
async function fail(message: string, field: typeof errorField.value = null) {
  error.value = message
  errorField.value = field
  if (!field) return
  await nextTick()
  const input = document.getElementById(field) as HTMLInputElement | null
  input?.focus()
  input?.select()
}

async function handleSetup() {
  error.value = ''
  errorField.value = null
  if (password.value !== confirmPassword.value) {
    return fail('Passwords do not match', 'confirm-password')
  }
  if (password.value.length < 8) {
    return fail('Password must be at least 8 characters', 'password')
  }
  loading.value = true
  try {
    const ok = await auth.setup(username.value, password.value)
    if (ok) {
      router.push('/admin')
    } else {
      fail('Setup failed. An admin account may already exist.')
    }
  } catch (e) {
    fail(e instanceof Error ? e.message : 'Setup failed')
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <AuthLayout>
    <template #header>
      <span class="text-[1.0625rem] font-bold tracking-[-0.02em]">OpenPosterDB</span>
    </template>

    <h1 class="text-[1.625rem] leading-tight font-bold tracking-[-0.025em] text-balance md:text-[2rem]">Create your admin account</h1>
    <p class="mt-2 text-muted-foreground">OpenPosterDB setup</p>

    <form class="mt-4 grid gap-3 md:mt-6 md:gap-4.5" :aria-busy="loading" @submit.prevent="handleSetup">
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
          class="lg:h-10.5 lg:text-base"
        />
      </div>
      <div class="grid gap-1.75">
        <div class="flex items-baseline justify-between gap-3">
          <Label for="password" class="text-md font-semibold">Password</Label>
          <span id="password-hint" class="text-sm text-muted-foreground">At least 8 characters</span>
        </div>
        <Input
          id="password"
          v-model="password"
          name="password"
          type="password"
          autocomplete="new-password"
          :aria-invalid="errorField === 'password' || undefined"
          :aria-describedby="errorField === 'password' ? 'setup-error' : 'password-hint'"
          required
          class="lg:h-10.5 lg:text-base"
        />
      </div>
      <div class="grid gap-1.75">
        <Label for="confirm-password" class="text-md font-semibold">Confirm password</Label>
        <Input
          id="confirm-password"
          v-model="confirmPassword"
          name="confirm-password"
          type="password"
          autocomplete="new-password"
          :aria-invalid="errorField === 'confirm-password' || undefined"
          :aria-describedby="errorField === 'confirm-password' ? 'setup-error' : undefined"
          required
          class="lg:h-10.5 lg:text-base"
        />
      </div>
      <p v-if="error" id="setup-error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <Button type="submit" size="lg" class="mt-1 w-full" :disabled="loading">
        {{ loading ? 'Creating account...' : 'Create admin account' }}
      </Button>
    </form>

    <template #art>
      <div class="set">
        <BlurImage src="/examples/caligari.webp" alt="The Cabinet of Dr. Caligari poster with rating badges" :width="580" :height="870" class="poster rounded-sm" />
        <BlurImage src="/examples/backdrop-caligari.webp" alt="The Cabinet of Dr. Caligari backdrop with ratings at the top right" :width="1920" :height="1080" class="backdrop rounded-sm" />
        <div class="logo">
          <BlurImage src="/examples/logo-caligari.webp" alt="The Cabinet of Dr. Caligari logo with ratings underneath" :width="780" :height="496" fit="contain" />
        </div>
      </div>
    </template>
  </AuthLayout>
</template>

<style scoped>
.set {
  display: grid;
  grid-template-columns: 3fr 8fr;
  gap: inherit;
}
.logo { display: none; }

@media (width >= 48rem) {
  .set {
    grid-template-columns: min(100%, (100svh - 7rem) * 0.42);
    justify-content: center;
  }
  .logo { display: block; padding: 1rem 2.5rem; }
}
/* Poster on the left, the backdrop and logo sharing its height on the right. */
@media (width >= 64rem) {
  .set {
    --h: min(100svh - 10rem, 43.75rem, (100vw - 36.5rem) / 1.17);
    grid-template: auto 1fr / calc(var(--h) * 2 / 3) calc(var(--h) / 2);
  }
  .poster { grid-row: 1 / 3; }
  .logo { display: grid; place-items: center; padding: 0 0.75rem; }
}
@media (width >= 106.25rem) {
  .set {
    --h: min(100svh - 12.5rem, 52.5rem);
    grid-template-columns: calc(var(--h) * 2 / 3) calc(var(--h) * 0.74);
  }
  .logo { padding: 0 3.75rem; }
}
</style>
