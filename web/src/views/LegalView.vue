<script setup lang="ts">
import { ArrowLeft } from "lucide-vue-next";
import NavButtons from "@/components/NavButtons.vue";
import PublicHeader from "@/components/PublicHeader.vue";
</script>

<template>
  <PublicHeader />
  <main class="mx-auto max-w-265 px-4 pt-4.5 pb-12 md:px-6 md:pt-9 md:pb-16 lg:px-8 lg:pt-14 lg:pb-20 wide:max-w-275 wide:pt-18">
        <div class="pb-7 md:pb-11">
          <router-link
            to="/"
            class="inline-flex min-h-11 items-center gap-2 font-[550] hover:text-primary lg:min-h-9"
          >
            <ArrowLeft class="size-4.25" aria-hidden="true" />
            Back
          </router-link>
          <h1 class="mt-1 text-3xl leading-tight font-bold tracking-[-0.025em] md:mt-3.5 md:text-[2.375rem]">Terms of Service</h1>
          <p class="mt-2.5 text-muted-foreground">
            Last updated: March 17, 2026
          </p>
        </div>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Service Description</h2>
          <div class="terms">
          <p>
            OpenPosterDB is an open-source service for generating and serving
            posters, logos, and backdrops with rating badge overlays for media
            servers. It can be self-hosted or accessed via the public instance
            at openposterdb.com. By using this service, whether self-hosted or
            through the public instance, you agree to the following terms.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Disclaimer</h2>
          <div class="terms">
          <p>
            OpenPosterDB is provided "as is" without warranty of any kind,
            express or implied. Ratings displayed are sourced from third-party
            services and are not verified by OpenPosterDB. This project is not
            endorsed by or affiliated with any of the rating sources or data
            providers it integrates with.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Intellectual Property</h2>
          <div class="terms">
          <p>
            All poster images, logos, backdrops, and metadata are sourced from
            third-party services (TMDB, Fanart.tv, etc.) and remain the property
            of their respective owners. Rating icons and trademarks belong to
            their respective owners (IMDb, Rotten Tomatoes, Metacritic,
            Letterboxd, Trakt, MyAnimeList, etc.). OpenPosterDB does not claim
            ownership of any third-party content.
          </p>
          <p>
            This product uses the TMDB API but is not endorsed or certified by
            TMDB.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">User Responsibilities</h2>
          <div class="terms">
          <p>
            Users are responsible for ensuring their use of OpenPosterDB
            complies with the terms of service of all integrated third-party
            APIs (TMDB, MDBList, OMDb, Fanart.tv). Users must obtain their own
            API keys where required and use them in accordance with each
            provider's terms.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Public Instance</h2>
          <div class="terms">
          <p>
            The public instance at openposterdb.com is provided as a convenience
            and may be subject to rate limits, usage restrictions, or downtime
            at any time without notice. There is no guarantee of availability,
            uptime, or data retention. We reserve the right to suspend or
            terminate access to any account or API key on the public instance at
            our sole discretion.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Abuse</h2>
          <div class="terms">
          <p>
            You may not use OpenPosterDB to engage in any activity that is
            abusive, or interferes with the operation of the service. Automated
            scraping, excessive API usage beyond reasonable limits, or
            redistribution of the service's output for commercial purposes
            without permission is prohibited.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Limitation of Liability</h2>
          <div class="terms">
          <p>
            In no event shall OpenPosterDB or its contributors be liable for any
            direct, indirect, incidental, special, or consequential damages
            arising from the use or inability to use this service, including but
            not limited to loss of data or inaccurate ratings display.
          </p>
          </div>
        </section>

        <section class="grid gap-x-8 gap-y-1.5 border-t py-6 md:grid-cols-[11.875rem_minmax(0,1fr)] md:py-7 lg:grid-cols-[16.25rem_minmax(0,1fr)] lg:gap-x-12">
          <h2 class="text-lg leading-snug font-[650] tracking-[-0.01em]">Changes to Terms</h2>
          <div class="terms">
          <p>
            These terms may be updated at any time. Continued use of the service
            constitutes acceptance of any changes.
          </p>
          </div>
        </section>

        <div class="border-t pt-7.5">
          <NavButtons class="justify-start! max-md:*:flex-auto max-md:*:first:basis-full" />
        </div>
  </main>
</template>

<style scoped>
@reference "@/assets/main.css";
.terms { @apply max-w-[66ch] space-y-3 text-base leading-relaxed text-pretty text-foreground-soft md:text-[1.0625rem]; }
</style>
