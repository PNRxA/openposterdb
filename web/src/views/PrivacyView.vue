<script setup lang="ts">
import LegalPage from "@/components/legal/LegalPage.vue";
import LegalSection from "@/components/legal/LegalSection.vue";
import { REPO_URL } from "@/components/landing/server";
</script>

<template>
  <LegalPage title="Privacy Policy" updated="December 25, 2026">
    <LegalSection heading="Scope">
      <p>
        This policy covers the public instance of OpenPosterDB at
        openposterdb.com, and the hosted Plex provider at
        plex.openposterdb.com.
      </p>
      <p>
        OpenPosterDB is open source, and this page is included in self-hosted
        copies too. If you are using a self-hosted instance, whoever runs it is
        responsible for its data practices, and this policy does not cover it.
      </p>
    </LegalSection>

    <LegalSection heading="IP Addresses">
      <p>
        OpenPosterDB uses your IP address in memory to limit how many image
        requests and sign-in attempts can be made. It does not save your IP
        address to its database.
      </p>
    </LegalSection>

    <LegalSection heading="API Keys">
      <p>
        For each API key, the database stores a hash of the key, its first 8
        characters, its name, which administrator created it, and when it was
        created and last used. This is used to check requests and to let
        administrators manage keys. The full key is not saved to the database.
      </p>
      <p>
        If image and rating preferences are set for a key, they are saved with
        it, so that they apply to the images requested with it.
      </p>
    </LegalSection>

    <LegalSection heading="Usage Counts">
      <p>
        OpenPosterDB keeps hourly totals of requests, including the number made
        with each API key, to see how busy the service is and how it is used.
        These counts do not record which titles were requested. They are deleted
        after about 90 days.
      </p>
    </LegalSection>

    <LegalSection heading="Administrator Accounts">
      <p>
        For administrators, the database stores a username, a hash of the
        password, and sign-in sessions, which are used to sign them in. A
        session expires after 7 days unless it is renewed by using the site.
      </p>
    </LegalSection>

    <LegalSection heading="Hosted Plex Provider">
      <p>
        If you use the hosted Plex provider, your Plex server sends it your API
        key and details of titles in your library, such as their IDs, names and
        years. It uses them to give Plex the addresses of matching images.
      </p>
      <p>
        The provider has no database. It may log title details for
        troubleshooting, but its own logs do not include your API key.
      </p>
    </LegalSection>

    <LegalSection heading="Cookies and Browser Storage">
      <p>
        When an administrator signs in, OpenPosterDB sets a sign-in cookie that
        lasts 7 days and keeps an access token in the browser's local storage.
        Another cookie remembers whether the admin sidebar is open.
      </p>
      <p>
        When you sign in with an API key, an access token is kept in the
        browser's session storage, which is cleared when you close the tab.
        The API docs page may save display preferences in local storage.
      </p>
      <p>
        OpenPosterDB does not set advertising or analytics cookies.
      </p>
    </LegalSection>

    <LegalSection heading="Website Analytics">
      <p>
        We use Cloudflare Web Analytics to see how often openposterdb.com is
        visited and how quickly its pages load. A small script records the page
        visited, the page that linked to it, your country, browser, operating
        system and device type, and page loading times.
      </p>
      <p>
        It does not use cookies or browser storage. Cloudflare says it discards
        your IP address and does not track individual visitors across sites. We
        can see this data for up to six months.
      </p>
    </LegalSection>

    <LegalSection heading="Server Logs">
      <p>
        Hosting and network providers, including Cloudflare, may log details of
        requests, such as your IP address and the address requested, for
        security and troubleshooting. The address of an image usually includes
        the title's ID and your API key. Addresses used by the hosted Plex
        provider include your API key too. These providers set their own
        retention periods.
      </p>
    </LegalSection>

    <LegalSection heading="Third Parties">
      <p>
        Cloudflare delivers and protects the site, so requests to it pass
        through Cloudflare.
      </p>
      <p>
        To find images and ratings, the server sends title identifiers to TMDB,
        MDBList, OMDb, Fanart.tv and Trakt, depending on its configuration. It
        never sends them your IP address or your OpenPosterDB API key.
      </p>
      <p>
        OpenPosterDB does not have access to your Trakt account. Personal data
        is not sold.
      </p>
    </LegalSection>

    <LegalSection heading="How Long Data Is Kept">
      <p>
        API key records and administrator accounts are kept until they are
        deleted. Usage counts are kept for about 90 days.
      </p>
    </LegalSection>

    <LegalSection heading="Contact and Deletion">
      <p>
        To ask a question or request deletion of your data,
        <a :href="`${REPO_URL}/issues`" target="_blank" rel="noopener noreferrer" class="font-[550] text-primary underline underline-offset-3">open an issue on GitHub</a>.
        Issues are public, so do not include API keys or private details.
      </p>
    </LegalSection>

    <LegalSection heading="Changes to This Policy">
      <p>
        This policy may be updated. The date at the top of this page shows when
        it last changed.
      </p>
    </LegalSection>
  </LegalPage>
</template>
