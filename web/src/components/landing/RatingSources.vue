<script setup lang="ts">
import BlurImage from '@/components/BlurImage.vue'

// In the server's default order (default_ratings_order in api/src/services/db.rs).
const SOURCES = [
  { key: 'mal', name: 'MyAnimeList', logo: 'mal', icon: 'mal', color: 'rgb(34, 60, 120)', url: 'https://myanimelist.net/' },
  { key: 'imdb', name: 'IMDb', logo: 'imdb', icon: 'imdb', color: 'rgb(180, 145, 15)', url: 'https://www.imdb.com/' },
  { key: 'lb', name: 'Letterboxd', logo: 'letterboxd', icon: 'lb', color: 'rgb(0, 155, 88)', url: 'https://letterboxd.com/' },
  { key: 'rt', name: 'Rotten Tomatoes critics', logo: 'Rotten_Tomatoes_critic_certified_fresh', icon: 'rt', color: 'rgb(185, 35, 8)', url: 'https://www.rottentomatoes.com/' },
  { key: 'mc', name: 'Metacritic', logo: 'metacritic', icon: 'mc', color: 'rgb(75, 150, 38)', url: 'https://www.metacritic.com/' },
  { key: 'rta', name: 'Rotten Tomatoes audience', logo: 'Rotten_Tomatoes_positive_audience', icon: 'rta', color: 'rgb(185, 35, 8)', url: 'https://www.rottentomatoes.com/' },
  { key: 'tmdb', name: 'TMDB', logo: 'tmdb', icon: 'tmdb', color: 'rgb(1, 155, 88)', url: 'https://www.themoviedb.org/' },
  { key: 'trakt', name: 'Trakt', logo: 'trakt', icon: 'trakt', color: 'rgb(175, 15, 45)', url: 'https://trakt.tv/' },
  { key: 'mdblist', name: 'MDBList', logo: 'mdblist', icon: 'mdblist', color: 'rgb(66, 132, 202)', url: 'https://mdblist.com/' },
  { key: 'ebert', name: 'Roger Ebert', logo: 'ebert', icon: 'ebert', color: 'rgb(232, 89, 12)', url: 'https://www.rogerebert.com/' },
]
</script>

<template>
  <section aria-labelledby="rating-sources" class="page-x pb-12 md:pb-16 lg:pb-24 wide:pb-28">
    <div class="mb-6 grid gap-x-8 gap-y-3 border-t pt-11 md:grid-cols-2 lg:mb-9 lg:pt-16">
      <h2 id="rating-sources" class="text-[1.6875rem] leading-tight font-bold tracking-[-0.025em] lg:text-[2rem] wide:text-[2.375rem]">Rating sources</h2>
      <p class="text-base leading-normal text-pretty text-muted-foreground lg:text-[1.0625rem]">
        Ten sources, shown here in their default order with their official logo and their icon style. A source with no
        score for a title is skipped. Reorder them with <code class="font-mono text-[0.9em]">ratings_order</code> or hide
        them with <code class="font-mono text-[0.9em]">ratings_exclude</code>.
      </p>
    </div>
    <ol class="border-b md:grid md:grid-flow-col md:grid-cols-2 md:grid-rows-5 md:gap-x-6 md:border-b-0 lg:gap-x-8" aria-label="Supported rating sources">
      <li
        v-for="(s, i) in SOURCES"
        :key="s.key"
        class="flex h-14 items-center border-t text-base md:h-16 md:nth-[5n]:border-b lg:text-[1.0625rem]"
      >
        <span class="w-7 shrink-0 text-sm tabular-nums text-muted-foreground" aria-hidden="true">{{ i + 1 }}</span>
        <span class="w-9 shrink-0"><BlurImage :src="`/icons/official/${s.logo}.webp`" alt="" :width="36" :height="32" fit="contain" /></span>
        <span class="mr-4 ml-3 grid size-8 shrink-0 place-items-center rounded-sm p-1.25" :style="{ backgroundColor: s.color }">
          <BlurImage :src="`/icons/${s.icon}.webp`" alt="" :width="28" :height="28" fit="contain" />
        </span>
        <a :href="s.url" target="_blank" rel="noopener noreferrer" class="inline-flex min-h-11 min-w-0 items-center leading-tight font-semibold hover:text-primary hover:underline">{{ s.name }}</a>
        <code class="ml-auto pl-3 font-mono text-sm text-muted-foreground">{{ s.key }}</code>
      </li>
    </ol>
  </section>
</template>
