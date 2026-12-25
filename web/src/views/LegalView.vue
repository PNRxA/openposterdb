<script setup lang="ts">
import LegalPage from "@/components/legal/LegalPage.vue";
import LegalSection from "@/components/legal/LegalSection.vue";
</script>

<template>
  <LegalPage title="Terms of Service" updated="December 25, 2026">
    <LegalSection heading="Service Description">
      <p>
        OpenPosterDB is an open-source service for generating and serving
        posters, logos, and backdrops with rating badge overlays for media
        servers. It can be self-hosted or accessed via the public instance
        at openposterdb.com. By using this service, whether self-hosted or
        through the public instance, you agree to the following terms.
      </p>
    </LegalSection>

    <LegalSection heading="Disclaimer">
      <p>
        OpenPosterDB is provided "as is" without warranty of any kind,
        express or implied. Ratings displayed are sourced from third-party
        services and are not verified by OpenPosterDB. This project is not
        endorsed by or affiliated with any of the rating sources or data
        providers it integrates with.
      </p>
    </LegalSection>

    <LegalSection heading="Intellectual Property">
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
      <p>
        OpenPosterDB uses Trakt but is not endorsed or certified by Trakt.
      </p>
    </LegalSection>

    <LegalSection heading="User Responsibilities">
      <p>
        Users are responsible for ensuring their use of OpenPosterDB
        complies with the terms of service of all integrated third-party
        APIs (TMDB, MDBList, OMDb, Fanart.tv). Users must obtain their own
        API keys where required and use them in accordance with each
        provider's terms.
      </p>
    </LegalSection>

    <LegalSection heading="Public Instance">
      <p>
        The public instance at openposterdb.com is provided as a convenience
        and may be subject to rate limits, usage restrictions, or downtime
        at any time without notice. There is no guarantee of availability,
        uptime, or data retention. We reserve the right to suspend or
        terminate access to any account or API key on the public instance at
        our sole discretion.
      </p>
    </LegalSection>

    <LegalSection heading="Abuse">
      <p>
        You may not use OpenPosterDB to engage in any activity that is
        abusive, or interferes with the operation of the service. Automated
        scraping, excessive API usage beyond reasonable limits, or
        redistribution of the service's output for commercial purposes
        without permission is prohibited.
      </p>
    </LegalSection>

    <LegalSection heading="Limitation of Liability">
      <p>
        In no event shall OpenPosterDB or its contributors be liable for any
        direct, indirect, incidental, special, or consequential damages
        arising from the use or inability to use this service, including but
        not limited to loss of data or inaccurate ratings display.
      </p>
    </LegalSection>

    <LegalSection heading="Changes to Terms">
      <p>
        These terms may be updated at any time. Continued use of the service
        constitutes acceptance of any changes.
      </p>
    </LegalSection>
  </LegalPage>
</template>
