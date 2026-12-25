<script setup lang="ts">
import { computed } from 'vue'
import type { CdnErrorKind, CdnStats } from '@/lib/api'
import { recent } from './format'

/** Why the server could not fetch the CDN's figures from Cloudflare, and what to do about it. */
const props = defineProps<{
  error: NonNullable<CdnStats['error']>
  /** Older figures are still up. */
  hasFigures: boolean
}>()

const PROBLEMS: Record<CdnErrorKind, { title: string; text: string }> = {
  unauthorized: {
    title: 'Cloudflare refused the API token.',
    text: 'It may be wrong, expired or deleted. Check CLOUDFLARE_ANALYTICS_TOKEN, then restart the server.',
  },
  no_permission: {
    title: "The API token may not read this zone's analytics.",
    text: 'Give the token in CLOUDFLARE_ANALYTICS_TOKEN the Analytics Read permission for the zone in CLOUDFLARE_ZONE_ID.',
  },
  zone_not_found: {
    title: 'Cloudflare could not find the zone.',
    text: 'Check CLOUDFLARE_ZONE_ID, then restart the server. The token in CLOUDFLARE_ANALYTICS_TOKEN has to cover this zone.',
  },
  unavailable: {
    title: 'Cloudflare does not offer CDN figures for this zone.',
    text: 'The plan of the zone in CLOUDFLARE_ZONE_ID does not include them.',
  },
  rate_limited: {
    title: 'Cloudflare is limiting requests for CDN figures.',
    text: 'There were too many in a short time. This should pass by itself.',
  },
  unreachable: {
    title: 'Could not reach Cloudflare.',
    text: 'Check that the server can connect to api.cloudflare.com. Cloudflare may also have a problem of its own.',
  },
  unexpected: {
    title: 'Cloudflare gave an unexpected answer.',
    text: "The server's log has the details.",
  },
}
// Newer servers may know more kinds.
const problem = computed(() => PROBLEMS[props.error.kind] ?? PROBLEMS.unexpected)
</script>

<template>
  <div role="alert" class="mb-3 rounded-md border border-destructive/40 px-3.5 py-2.5 text-sm" data-testid="cdn-problem">
    <p class="font-[650]">{{ problem.title }}</p>
    <p class="max-w-[75ch] text-pretty wrap-anywhere">{{ problem.text }}</p>
    <p class="mt-1 max-w-[75ch] text-pretty text-muted-foreground">
      Last tried: {{ recent(new Date(error.at * 1000)) }}. The server keeps trying.
      Until it succeeds, {{ hasFigures ? "the CDN's part below may be out of date or incomplete" : 'requests that the CDN answers are missing below' }}.
      Images and the server's own counts are not affected.
    </p>
  </div>
</template>
