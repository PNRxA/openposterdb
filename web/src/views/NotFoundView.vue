<script setup lang="ts">
import BlurImage from '@/components/BlurImage.vue'
import NavButtons from '@/components/NavButtons.vue'
import PublicHeader from '@/components/PublicHeader.vue'

// The gap is the missing page.
const posters = [
  { slug: 'nosferatu', title: 'Nosferatu' },
  { slug: 'metropolis', title: 'Metropolis' },
  { slug: 'caligari', title: 'The Cabinet of Dr. Caligari' },
  null,
  { slug: 'phantom', title: 'The Phantom of the Opera' },
  { slug: 'trip-to-moon', title: 'A Trip to the Moon' },
]
</script>

<template>
  <div class="gutters-public flex min-h-svh flex-col">
    <PublicHeader />
    <main class="page-x flex flex-1 flex-col justify-center gap-7 py-6 md:gap-9 md:py-7 lg:gap-11 lg:py-10">
      <div class="row grid w-full grid-cols-3 gap-2 md:gap-4 lg:grid-cols-6 lg:gap-5">
        <template v-for="p in posters" :key="p?.slug">
          <BlurImage
            v-if="p"
            :src="`/examples/${p.slug}.webp`"
            :alt="`${p.title} poster with rating badges`"
            :width="580"
            :height="870"
            class="rounded-sm"
          />
          <div
            v-else
            aria-hidden="true"
            class="grid aspect-[2/3] place-items-center rounded-sm border-[1.5px] border-dashed border-control bg-muted text-[2.5rem] font-bold tracking-[-0.04em] md:text-7xl lg:text-[clamp(2.75rem,4.6vw,5.25rem)]"
          >
            404
          </div>
        </template>
      </div>
      <div class="flex flex-col gap-x-10 gap-y-5 md:items-start lg:flex-row lg:items-center lg:justify-between lg:gap-y-7">
        <h1 class="text-[1.625rem] leading-tight font-bold tracking-[-0.025em] text-balance md:text-[2rem]">
          <span class="sr-only">404. </span>This scene didn't make the final cut.
        </h1>
        <NavButtons primary-label="Go home" primary-to="/" class="max-md:*:flex-auto max-md:*:first:basis-full" />
      </div>
    </main>
  </div>
</template>

<style scoped>
/* Two rows of posters have to leave room for the message below them. */
@media (48rem <= width < 64rem) {
  .row { max-width: calc(100svh - 20.5rem); margin-inline: auto; }
}
</style>
