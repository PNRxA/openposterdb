<script setup lang="ts">
import { version } from '../../../package.json'
import { REPO_URL } from './server'

const SERVICES: { name: string; url: string; keyUrl?: string; text: string }[] = [
  { name: 'TMDB', url: 'https://www.themoviedb.org/', keyUrl: 'https://www.themoviedb.org/settings/api', text: 'Movie and TV metadata and artwork' },
  { name: 'MDBList', url: 'https://mdblist.com/', keyUrl: 'https://mdblist.com/preferences/', text: 'Aggregated ratings' },
  { name: 'OMDb', url: 'https://www.omdbapi.com/', keyUrl: 'https://www.omdbapi.com/apikey.aspx', text: 'Alternative ratings source' },
  { name: 'Fanart.tv', url: 'https://fanart.tv/', keyUrl: 'https://fanart.tv/get-an-api-key/', text: 'Fan art, logos and backdrops' },
  { name: 'RPDB', url: 'https://ratingposterdb.com/', text: 'The original inspiration' },
  { name: 'Simple Icons', url: 'https://simpleicons.org/', text: 'Brand icons' },
]
const link = 'inline-flex min-h-11 items-center hover:text-primary lg:min-h-8'
</script>

<template>
  <footer class="page-x pt-10 pb-6 md:pt-12 lg:pt-16 lg:pb-8">
    <h2 class="mb-4 text-[1.375rem] font-bold tracking-[-0.02em]">Acknowledgements</h2>
    <ul class="grid grid-cols-2 gap-x-6 gap-y-5 md:grid-cols-3 lg:grid-cols-6">
      <li v-for="s in SERVICES" :key="s.name" class="text-muted-foreground">
        <a :href="s.url" target="_blank" rel="noopener noreferrer" :class="link" class="font-semibold text-foreground">{{ s.name }}</a>
        <p>{{ s.text }}</p>
        <a
          v-if="s.keyUrl"
          :href="s.keyUrl"
          target="_blank"
          rel="noopener noreferrer"
          :class="link"
          class="text-sm underline underline-offset-3"
        >Get API key<span class="sr-only"> for {{ s.name }}</span></a>
      </li>
    </ul>
    <div class="mt-8 flex flex-col gap-3 border-t pt-4 text-muted-foreground lg:mt-12 lg:flex-row lg:items-start lg:justify-between lg:gap-12">
      <p class="max-w-[72ch]">
        This product uses the TMDB API but is not endorsed or certified by TMDB.
        OpenPosterDB uses Trakt but is not endorsed or certified by Trakt.
        It is also not endorsed by or affiliated with MDBList, OMDb, Fanart.tv, RPDB, Simple Icons, IMDb, Rotten
        Tomatoes, Metacritic, Trakt, Letterboxd, MyAnimeList or Roger Ebert. Their names and logos belong to their
        owners.
      </p>
      <nav aria-label="Footer" class="flex shrink-0 flex-wrap items-center gap-x-6 font-[550] text-foreground">
        <router-link to="/legal" :class="link">Terms of Service</router-link>
        <router-link to="/privacy" :class="link">Privacy Policy</router-link>
        <router-link to="/docs" :class="link">API docs</router-link>
        <a :href="REPO_URL" target="_blank" rel="noopener noreferrer" :class="link">GitHub</a>
        <span class="font-normal text-muted-foreground">v{{ version }}</span>
      </nav>
    </div>
  </footer>
</template>
