<script setup lang="ts">
import PublicHeader from '@/components/PublicHeader.vue'
import ImageExamples from '@/components/landing/ImageExamples.vue'
import LandingFooter from '@/components/landing/LandingFooter.vue'
import MediaServers from '@/components/landing/MediaServers.vue'
import RatingSources from '@/components/landing/RatingSources.vue'
import SelfHost from '@/components/landing/SelfHost.vue'
import UrlBuilder from '@/components/landing/UrlBuilder.vue'

const tagline =
  'Self-hosted posters, logos and backdrops with the ratings already on them, for Jellyfin, Plex and any client that loads images by URL.'
</script>

<template>
  <div class="gutters-public">
    <PublicHeader :tagline="tagline" :links="[{ label: 'Self-host', href: '#host' }]" />
    <main>
      <UrlBuilder />
      <ImageExamples />
      <RatingSources />
      <MediaServers />
      <SelfHost />
    </main>
    <LandingFooter />
  </div>
</template>
