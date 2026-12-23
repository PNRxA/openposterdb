<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { ChevronRight, Loader2 } from 'lucide-vue-next'
import ImageOptionFields from '@/components/landing/ImageOptionFields.vue'
import { serverUrl } from '@/components/landing/server'
import { imageExt, imagePath, useImageOptions, type IdType, type ImageType } from '@/components/landing/useImageOptions'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { FREE_API_KEY } from '@/lib/constants'
import { useAuthStore } from '@/stores/auth'

const isOpen = ref(false)
const auth = useAuthStore()

// The server's own render settings, so "Default (...)" says what the free key
// really produces. Null until loaded; the form then just says "Default".
const opts = useImageOptions(computed(() => auth.freeKeyDefaults))
onMounted(() => {
  if (auth.freeApiKeyEnabled) auth.loadFreeKeyDefaults()
})

const idType = ref<IdType>('imdb')
const idValue = ref('tt0013442')
const idPlaceholder = computed(
  () => ({ imdb: 'tt0013442', tmdb: 'movie-872585 or episode-1396-S1E1', tvdb: '253573' })[idType.value],
)

const urlFor = (id: string) =>
  `${serverUrl()}/${FREE_API_KEY}${imagePath(idType.value, opts.imageType, id, opts.query)}`
const curlExample = computed(() => {
  const id = idValue.value.trim() || idPlaceholder.value.split(' ')[0]!
  return `curl -o ${opts.imageType}.${imageExt(opts.imageType)} "${urlFor(id)}"`
})

const fetchError = ref('')
const fetchLoading = ref(false)
const result = ref<{ src: string; type: ImageType } | null>(null)

function showResult(next: typeof result.value) {
  if (result.value) URL.revokeObjectURL(result.value.src)
  result.value = next
}
onUnmounted(() => showResult(null))

async function handleFetch() {
  const id = idValue.value.trim()
  if (!id || fetchLoading.value) return
  fetchError.value = ''
  fetchLoading.value = true
  const type = opts.imageType
  try {
    const res = await fetch(urlFor(id))
    if (!res.ok) throw new Error(res.status === 404 ? 'Not found. Check the ID and try again.' : `Server error (${res.status})`)
    showResult({ src: URL.createObjectURL(await res.blob()), type })
  } catch (e) {
    fetchError.value = e instanceof Error && e.message ? e.message : 'Failed to fetch. Check the ID and try again.'
    showResult(null)
  } finally {
    fetchLoading.value = false
  }
}
</script>

<template>
  <section v-if="auth.freeApiKeyEnabled" aria-labelledby="free-key-title" data-testid="free-api-key-card">
    <h2 id="free-key-title" class="font-[650]">Free API key</h2>
    <p class="mt-0.5 text-muted-foreground">For poster serving. Read-only, uses the global defaults.</p>
    <code class="mt-3.5 flex h-11 items-center rounded-md border border-input bg-muted px-3 font-mono text-md font-semibold text-primary select-all lg:h-10.5">{{ FREE_API_KEY }}</code>
    <Collapsible v-model:open="isOpen" class="mt-2">
      <CollapsibleTrigger as-child>
        <Button variant="ghost" class="-ml-2 px-2 text-md">
          <ChevronRight class="transition-transform" :class="isOpen && 'rotate-90'" aria-hidden="true" />
          Try it out
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent class="pt-3">
        <form class="grid gap-5" @submit.prevent="handleFetch">
          <div class="grid grid-cols-2 gap-x-4 gap-y-4">
            <div class="grid gap-1.5">
              <Label for="free-id-type" class="font-semibold">ID type</Label>
              <Select v-model="idType">
                <SelectTrigger id="free-id-type" class="w-full"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="imdb">IMDb</SelectItem>
                  <SelectItem value="tmdb">TMDB</SelectItem>
                  <SelectItem value="tvdb">TVDB</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="grid gap-1.5">
              <Label for="free-image-type" class="font-semibold">Image type</Label>
              <Select v-model="opts.imageType">
                <SelectTrigger id="free-image-type" class="w-full"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="poster">Poster</SelectItem>
                  <SelectItem value="logo">Logo</SelectItem>
                  <SelectItem value="backdrop">Backdrop</SelectItem>
                  <SelectItem value="episode">Episode</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="col-span-2 grid gap-1.5">
              <Label for="free-id-value" class="font-semibold">Title ID</Label>
              <Input
                id="free-id-value"
                v-model="idValue"
                type="text"
                :placeholder="idPlaceholder"
                required
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                class="font-mono"
              />
            </div>
          </div>
          <ImageOptionFields :opts="opts" />
          <code class="block rounded-md border bg-muted px-3 py-2.5 font-mono text-xs leading-5 break-all select-all">{{ curlExample }}</code>
          <Button type="submit" :disabled="fetchLoading">
            <Loader2 v-if="fetchLoading" class="animate-spin" aria-hidden="true" />
            {{ fetchLoading ? 'Fetching...' : 'Fetch' }}
          </Button>
        </form>
        <p v-if="fetchError" role="alert" class="mt-3 text-sm text-destructive">{{ fetchError }}</p>
        <img
          v-if="result"
          :src="result.src"
          alt="Fetched result"
          class="mt-4 w-full"
          :class="[result.type === 'poster' && 'max-w-50', result.type !== 'logo' && 'rounded-sm']"
        />
      </CollapsibleContent>
    </Collapsible>
  </section>
</template>
