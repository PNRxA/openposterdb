<script setup lang="ts">
import CopyButton from './CopyButton.vue'
import { DOCS_URL, REPO_URL } from './server'

// The command and the advice around it follow README.md and docs/deployment.md.
const LINES: { flag: string; name?: string; rest?: string; strong?: string; text?: string; link?: { label: string; url: string } }[] = [
  { flag: 'docker run -d' },
  { flag: '  -p 3000:3000', text: 'The web address and API port' },
  { flag: '  -e ', name: 'TMDB_API_KEY', rest: '=your_key', strong: 'Required.', text: 'Supplies the artwork.', link: { label: 'Get a TMDB key', url: 'https://www.themoviedb.org/settings/api' } },
  { flag: '  -e ', name: 'MDBLIST_API_KEY', rest: '=your_key', strong: 'Recommended.', text: 'One key covers nine rating sources.', link: { label: 'Get an MDBList key', url: 'https://mdblist.com/preferences/' } },
  { flag: '  -e ', name: 'JWT_SECRET', rest: '=$(openssl rand -hex 32)', strong: 'Required.', text: 'Signs admin logins. The command generates one.' },
  { flag: '  -v openposterdb-cache:/data/cache', text: 'Keeps cached images between updates' },
  { flag: '  -v openposterdb-db:/data/db', text: 'Keeps your accounts, keys and settings' },
  { flag: '  pnrxa/openposterdb' },
]
const COMMAND = LINES.map((l) => `${l.flag}${l.name ?? ''}${l.rest ?? ''}`).join(' \\\n')

const COMPOSE = 'cp api/.env.example .env\ndocker compose up -d'
const CADDY = 'posters.example.com {\n\treverse_proxy openposterdb:3000\n}'
</script>

<template>
  <section id="host" aria-labelledby="host-title" class="page-x border-y bg-muted py-12 md:py-14 lg:py-20">
    <div class="max-w-150">
      <h2 id="host-title" class="text-[1.6875rem] leading-tight font-bold tracking-[-0.025em] lg:text-[2rem] wide:text-[2.375rem]">Host it yourself</h2>
      <p class="mt-3.5 text-base leading-normal text-pretty text-muted-foreground lg:text-[1.0625rem]">
        One Docker container. Fill in your keys, run the command, then open
        <code class="font-mono text-[0.9em]">http://localhost:3000</code> and create your admin account.
      </p>
    </div>

    <div class="relative -mx-4 mt-6 border-y border-input bg-background p-4 md:mx-0 md:rounded-md md:border md:px-5.5 md:py-5 lg:mt-9 lg:px-7">
      <CopyButton :text="COMMAND" label="Copy command" variant="outline" class="mb-3 w-full md:absolute md:top-3 md:right-3 md:mb-0 md:w-auto lg:top-4 lg:right-4" />
      <dl class="md:grid md:grid-cols-[auto_minmax(0,1fr)] md:gap-x-7 lg:gap-x-14">
        <template v-for="(l, i) in LINES" :key="l.flag + l.name">
          <dt class="pt-2.5 font-mono text-[0.84375rem] whitespace-pre-wrap [overflow-wrap:anywhere] md:flex md:min-h-13 md:items-center md:pt-0 md:text-sm md:whitespace-pre lg:min-h-10.5 lg:text-base">
            <span>{{ l.flag }}<b v-if="l.name" class="font-[650] text-primary">{{ l.name }}</b>{{ l.rest }}{{ i < LINES.length - 1 ? ' \\' : '' }}</span>
          </dt>
          <dd class="pl-4 text-sm text-muted-foreground max-md:empty:hidden md:flex md:min-h-13 md:flex-wrap md:content-center md:gap-x-1.5 md:pl-0 md:text-md lg:min-h-10.5 lg:text-base">
            <template v-if="l.text">
              <span><b v-if="l.strong" class="font-semibold text-foreground">{{ l.strong }}</b>{{ l.strong ? ` ${l.text}` : l.text }}</span>
              <a v-if="l.link" :href="l.link.url" target="_blank" rel="noopener noreferrer" class="flex min-h-11 w-fit items-center font-[550] text-primary underline underline-offset-3 lg:min-h-0">{{ l.link.label }}</a>
            </template>
          </dd>
        </template>
      </dl>
    </div>
    <p class="mt-4 max-w-190 text-muted-foreground">
      Opening the admin pages over plain HTTP? Add <code class="font-mono text-sm text-foreground">-e COOKIE_SECURE=false</code>,
      or the browser drops the sign-in cookie.
      <a :href="`${DOCS_URL}/configuration.md`" target="_blank" rel="noopener noreferrer" class="flex min-h-11 w-fit items-center font-[550] text-primary underline underline-offset-3 lg:min-h-9">All settings</a>
    </p>

    <div class="mt-10 grid gap-x-8 gap-y-9 md:grid-cols-2 lg:mt-14">
      <div class="flex min-w-0 flex-col">
        <h3 class="text-lg font-[650]">Docker Compose</h3>
        <p class="mt-1.5 text-muted-foreground">
          The recommended way. In a copy of the repository, create the env file, fill in your keys and start it.
          <a :href="`${REPO_URL}#docker-compose-recommended`" target="_blank" rel="noopener noreferrer" class="flex min-h-11 w-fit items-center font-[550] text-primary underline underline-offset-3 lg:min-h-9">Compose instructions</a>
        </p>
        <pre class="mt-4 flex-1 rounded-md border border-input bg-background p-4 font-mono text-sm leading-6 whitespace-pre-wrap">{{ COMPOSE }}</pre>
      </div>
      <div class="flex min-w-0 flex-col">
        <h3 class="text-lg font-[650]">Reverse proxy</h3>
        <p class="mt-1.5 text-muted-foreground">
          Going public? Put it behind a proxy with TLS. Caddy gets its certificates automatically, and Cloudflare can cache images at the edge.
          <a :href="`${DOCS_URL}/deployment.md`" target="_blank" rel="noopener noreferrer" class="flex min-h-11 w-fit items-center font-[550] text-primary underline underline-offset-3 lg:min-h-9">Deployment guide</a>
        </p>
        <pre class="mt-4 flex-1 rounded-md border border-input bg-background p-4 font-mono text-sm leading-6 whitespace-pre-wrap [tab-size:2]" aria-label="Example Caddyfile">{{ CADDY }}</pre>
      </div>
    </div>

    <dl class="mt-10 grid gap-x-8 gap-y-6 border-t pt-8 md:grid-cols-3 lg:mt-14">
      <div>
        <dt class="font-semibold">Admin pages</dt>
        <dd class="mt-1 text-muted-foreground">Create and manage API keys, with separate image settings per key for different media servers.</dd>
      </div>
      <div>
        <dt class="font-semibold">Cached</dt>
        <dd class="mt-1 text-muted-foreground">Images are kept in memory and on disk for fast delivery.</dd>
      </div>
      <div>
        <dt class="font-semibold">RPDB compatible</dt>
        <dd class="mt-1 text-muted-foreground">Drop-in replacement for RPDB with full API compatibility.</dd>
      </div>
    </dl>
  </section>
</template>
