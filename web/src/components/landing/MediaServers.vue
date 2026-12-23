<script setup lang="ts">
import { computed } from 'vue'
import { ExternalLink } from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import CopyButton from './CopyButton.vue'
import UrlText from './UrlText.vue'
import { apiKeyText, DOCS_URL, serverUrl } from './server'

// Steps and URLs follow docs/media-servers.md.
const auth = useAuthStore()
const base = computed(() => `${serverUrl()}/${apiKeyText(auth.freeApiKeyEnabled)}`)

const SERVERS = computed(() => [
  {
    name: 'Jellyfin',
    text: 'Add the plugin repository under Dashboard, Plugins, Repositories. Install OpenPosterDB from the Catalog, restart Jellyfin, then set the base URL and API key in the plugin settings.',
    guide: 'jellyfin',
    link: { label: 'Jellyfin plugin', url: 'https://github.com/PNRxA/jellyfin-plugin-openposterdb' },
    urls: [
      { label: 'Plugin repository', url: 'https://raw.githubusercontent.com/PNRxA/jellyfin-plugin-openposterdb/main/manifest.json' },
    ],
  },
  {
    name: 'Plex',
    text: 'Needs Plex Media Server 1.43 or newer. Add both providers under Settings, Manage, Metadata Agents, then pair each with the matching Plex agent. Replace {api_key} with your API key. The provider API is in beta.',
    guide: 'plex',
    link: { label: 'Plex provider', url: 'https://github.com/PNRxA/openposterdb-plex-provider' },
    urls: [
      { label: 'Movies provider', url: 'https://plex.openposterdb.com/{api_key}/movie' },
      { label: 'TV provider', url: 'https://plex.openposterdb.com/{api_key}/tv' },
    ],
  },
  {
    name: 'aiometadata',
    text: 'Set these URL templates in your aiometadata configuration.',
    guide: 'aiometadata',
    link: { label: 'aiometadata', url: 'https://github.com/cedya77/aiometadata' },
    urls: [
      { label: 'Poster', url: `${base.value}/imdb/poster-default/{imdb_id}.jpg` },
      { label: 'Background', url: `${base.value}/tmdb/backdrop-default/{type}-{tmdb_id}.jpg?imageSize=large` },
      { label: 'Logo', url: `${base.value}/tmdb/logo-default/{type}-{tmdb_id}.png` },
      { label: 'Episode', url: `${base.value}/imdb/episode-default/episode-{imdb_id}-S{season}E{episode}.jpg` },
    ],
  },
])
</script>

<template>
  <section id="media-servers" aria-labelledby="media-servers-title" class="page-x border-t py-12 md:py-16 lg:py-20">
    <div class="mb-6 grid gap-x-8 gap-y-3 md:grid-cols-2 lg:mb-9">
      <h2 id="media-servers-title" class="text-[1.6875rem] leading-tight font-bold tracking-[-0.025em] lg:text-[2rem] wide:text-[2.375rem]">Connect your media server</h2>
      <p class="text-base leading-normal text-pretty text-muted-foreground lg:text-[1.0625rem]">
        Any client that fetches images by URL works. It is a drop-in replacement for RPDB: use this server's address in
        place of <code class="font-mono text-[0.9em]">https://<wbr>api.ratingposterdb.com</code>.
      </p>
    </div>
    <div v-for="s in SERVERS" :key="s.name" class="grid gap-x-8 gap-y-4 border-t py-6 md:grid-cols-2 lg:py-7">
      <div class="max-w-140">
        <h3 class="text-lg font-[650]">{{ s.name }}</h3>
        <p class="mt-1.5 text-foreground-soft">{{ s.text }}</p>
        <p class="mt-1 flex flex-wrap gap-x-6">
          <a :href="`${DOCS_URL}/media-servers.md#${s.guide}`" target="_blank" rel="noopener noreferrer" class="link">{{ s.name }} guide</a>
          <a :href="s.link.url" target="_blank" rel="noopener noreferrer" class="link">{{ s.link.label }} on GitHub <ExternalLink class="size-3.5" aria-hidden="true" /></a>
        </p>
      </div>
      <dl class="min-w-0">
        <div v-for="u in s.urls" :key="u.label" class="flex items-center gap-4 border-t py-2.5 first:border-t-0 first:pt-0 last:pb-0">
          <div class="min-w-0 flex-1">
            <dt class="text-sm font-semibold">{{ u.label }}</dt>
            <dd class="font-mono text-xs text-muted-foreground"><UrlText :text="u.url" /></dd>
          </div>
          <CopyButton :text="u.url" variant="outline" :aria-label="`Copy ${s.name} ${u.label.toLowerCase()} URL`" />
        </div>
      </dl>
    </div>
  </section>
</template>

<style scoped>
@reference "@/assets/main.css";
.link { @apply inline-flex min-h-11 items-center gap-1.5 font-[550] text-primary underline underline-offset-3 lg:min-h-9; }
</style>
