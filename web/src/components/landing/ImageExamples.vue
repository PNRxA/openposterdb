<script setup lang="ts">
import BlurImage from '@/components/BlurImage.vue'
import { EXAMPLE_TITLES } from './examples'

const LOGOS = [
  { slug: 'the-general', width: 780, height: 282, alt: 'The General logo with rating badges', class: 'bg-muted border-t md:border-t-0 md:border-l' },
  { slug: 'safety-last', width: 780, height: 277, alt: 'Safety Last! logo with rating badges', class: 'bg-[#14161a]' },
  { slug: 'phantom', width: 780, height: 465, alt: 'The Phantom of the Opera logo with rating badges', class: 'bg-[#565d6b]' },
]
const EPISODES = [
  { file: 'episode-bonanza', alt: 'Episode still with an IMDb 7.0 badge', label: 'Standard still' },
  { file: 'episode-bonanza-blur', alt: 'The same still blurred, with the badge still sharp', label: 'Spoiler blur on', param: '?blur=true' },
]
</script>

<template>
  <section aria-labelledby="posters" class="page-x py-12 lg:py-22 wide:py-28">
    <div class="mb-6 grid gap-x-8 gap-y-3 md:grid-cols-2 lg:mb-9">
      <h2 id="posters" class="heading">Posters</h2>
      <p class="body">Rating badges go straight onto your movie and TV posters, in the position and style you choose.</p>
    </div>
    <ul class="grid grid-cols-2 gap-x-3 gap-y-5 md:grid-cols-4 lg:gap-x-4 wide:grid-cols-8">
      <li v-for="t in EXAMPLE_TITLES" :key="t.slug">
        <BlurImage :src="`/examples/${t.slug}.webp`" :alt="`${t.title} poster with rating badges`" :width="580" :height="870" class="rounded-sm" />
        <p class="mt-2 text-sm text-muted-foreground">{{ t.title }} ({{ t.year }})</p>
      </li>
    </ul>
  </section>

  <section
    aria-labelledby="backdrops"
    class="page-x grid gap-7 border-t py-12 md:py-16 lg:grid-cols-[18.75rem_minmax(0,1fr)] lg:gap-16 lg:py-22 wide:grid-cols-[25rem_minmax(0,1fr)] wide:gap-20 wide:py-28"
  >
    <div class="contents lg:flex lg:flex-col">
      <div>
        <h2 id="backdrops" class="heading">Backdrops</h2>
        <p class="body mt-3.5">Wide artwork with the ratings stacked at the top right, or in any of eight positions.</p>
      </div>
      <dl class="facts order-2 grid grid-cols-[6rem_minmax(0,1fr)] lg:mt-auto">
        <dt>Position</dt>
        <dd>Corners, edges, top or bottom center</dd>
        <dt>Edge inset</dt>
        <dd>0 to 50%, for players that crop the picture</dd>
        <dt>Sizes</dt>
        <dd>1280 × 720<br>1920 × 1080<br>3840 × 2160</dd>
      </dl>
    </div>
    <BlurImage src="/examples/backdrop-metropolis.webp" alt="Metropolis backdrop with ratings at the top right" :width="1920" :height="1080" class="self-start rounded-sm" />
  </section>

  <section aria-labelledby="logos" class="grid border-y md:grid-cols-2">
    <div class="page-x py-9 md:pt-14 lg:pr-40">
      <h2 id="logos" class="heading">Logos</h2>
      <p class="body mt-3.5">Title logos as transparent PNGs, with the ratings in a row underneath. They sit on whatever your client puts behind them.</p>
    </div>
    <div v-for="l in LOGOS" :key="l.slug" class="grid h-55 place-items-center px-6 md:h-70 lg:h-87.5 wide:h-110" :class="l.class">
      <BlurImage
        :src="`/examples/logo-${l.slug}.webp`"
        :alt="l.alt"
        :width="l.width"
        :height="l.height"
        fit="contain"
        class="max-w-67.5 md:max-w-75 lg:max-w-107.5 wide:max-w-135"
      />
    </div>
  </section>

  <section
    aria-labelledby="episodes"
    class="page-x grid items-start gap-x-4 gap-y-6 py-12 md:grid-cols-2 md:py-16 lg:grid-cols-[1fr_1fr_18.75rem] lg:py-22 wide:grid-cols-[1fr_1fr_25rem] wide:py-28"
  >
    <div class="md:col-span-2 md:max-w-150 lg:order-last lg:col-span-1 lg:pl-12 wide:pl-18">
      <h2 id="episodes" class="heading">Episodes</h2>
      <p class="body mt-3.5">Stills show the rating of that episode. Turn on spoiler blur and the picture is blurred while the badge stays sharp.</p>
    </div>
    <figure v-for="e in EPISODES" :key="e.file">
      <BlurImage :src="`/examples/${e.file}.webp`" :alt="e.alt" :width="780" :height="439" class="rounded-sm" />
      <figcaption class="mt-3 flex justify-between gap-4">
        <span class="font-semibold">{{ e.label }}</span>
        <code v-if="e.param" class="font-mono text-sm text-muted-foreground">{{ e.param }}</code>
      </figcaption>
    </figure>
  </section>
</template>

<style scoped>
@reference "@/assets/main.css";
.heading { @apply text-[1.6875rem] leading-tight font-bold tracking-[-0.025em] lg:text-[2rem] wide:text-[2.375rem]; }
.body { @apply text-base leading-normal text-pretty text-muted-foreground lg:text-[1.0625rem]; }
.facts dt { @apply border-t py-2.75 font-semibold; }
.facts dd { @apply border-t py-2.75 text-muted-foreground; }
</style>
