# Deploying to the Public Internet

If you plan to expose OpenPosterDB to external users, put it behind a reverse proxy with TLS and (optionally) a CDN. The sections below cover using Caddy as the reverse proxy and Cloudflare as the CDN.

- [Reverse proxy with Caddy](#reverse-proxy-with-caddy)
- [Deploying behind Cloudflare](#cloudflare)

## Reverse proxy with Caddy

The repository includes a [`Caddyfile.example`](../Caddyfile.example). Copy it, replace the domain, and add a Caddy service to your compose file:

```yaml
services:
  caddy:
    image: caddy:2
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - ./Caddyfile:/etc/caddy/Caddyfile
      - caddy-data:/data
    restart: unless-stopped

  openposterdb:
    image: pnrxa/openposterdb:latest
    environment:
      # refer to docker-compose.yml
    volumes:
      - openposterdb-data:/data
    restart: unless-stopped

volumes:
  caddy-data:
  openposterdb-data:
```

Caddy automatically provisions TLS certificates via Let's Encrypt. No extra configuration is needed — just point your DNS A record to the server's IP.

## Cloudflare

When Cloudflare sits in front of your origin, you can enable two environment flags that significantly reduce origin load:

```env
ENABLE_CDN_REDIRECTS=true
EXTERNAL_CACHE_ONLY=true
```

- **`ENABLE_CDN_REDIRECTS`** makes poster requests redirect to content-addressed `/c/` URLs so Cloudflare deduplicates cache entries across users with identical settings (see [Architecture → CDN caching](architecture.md#cdn-caching))
- **`EXTERNAL_CACHE_ONLY`** skips image file writes to disk, relying on Cloudflare's edge cache for long-term storage and the in-memory cache for short-term deduplication. SQLite metadata (release dates, available rating sources) is still written so cache keys and CDN TTLs can be computed without external API calls

Use the same Caddy + OpenPosterDB compose setup from the [reverse proxy section](#reverse-proxy-with-caddy), adding the two CDN flags and bumping the in-memory cache. The key changes to the `openposterdb` environment:

```yaml
      # Add these to your existing environment block
      ENABLE_CDN_REDIRECTS: "true"
      EXTERNAL_CACHE_ONLY: "true"
      IMAGE_MEM_CACHE_MB: ${IMAGE_MEM_CACHE_MB:-1024}
```

> `CACHE_DIR` can be omitted because no images are written to disk. The volume is still needed for the SQLite database (`DB_DIR`). `IMAGE_MEM_CACHE_MB` is increased to 1024 because the in-memory cache is the only deduplication layer before Cloudflare — size it to fit your server's available RAM.

### Cloudflare configuration

1. **DNS**: Add an A record pointing to your server's IP with the orange cloud (Proxied) enabled.

2. **SSL/TLS**: Go to **SSL/TLS > Overview** and set the mode to **Full (strict)**. This encrypts traffic between Cloudflare and your origin. Caddy's auto-TLS handles the origin certificate, or you can use a [Cloudflare Origin CA certificate](https://developers.cloudflare.com/ssl/origin-configuration/origin-ca/).

3. **Cache Rules**: Cloudflare already caches `.jpg` and `.png` responses by default. The origin sets a dynamic `Cache-Control` header based on film age (1 day for new releases, up to 1 year for older films). To ensure Cloudflare respects this, add a cache rule:
   - Go to **Caching > Cache Rules** and create a rule:
     - **When**: URI Path starts with `/c/`
     - **Then**: **Eligible for cache**, set **Edge TTL** to **Respect origin**
   - This ensures new releases get short edge TTLs (so updated ratings propagate quickly) while old films stay cached for up to a year.
   - The rule must cover all of `/c/`: URLs without a file extension are not cached by default, and the image preview in the admin pages loads the CDN's copies from there.

4. **Tiered Cache**: Go to **Caching > Tiered Cache** and enable **Smart Tiered Caching**. This reduces origin hits by allowing Cloudflare's upper-tier data centers to serve cache hits to lower-tier ones.

5. **Static Assets**: The web UI's static assets (JS, CSS, fonts, images) are built by Vite with content hashes in their filenames (e.g. `assets/index-abc123.js`), making them safe to cache aggressively. Add a second cache rule:
   - **When**: URI Path starts with `/assets/`
   - **Then**: **Eligible for cache**, set **Edge TTL** to 1 year, **Browser TTL** to 1 year
   - These files are immutable — when the app is redeployed, Vite generates new filenames, so stale cache entries are never served.
   - The SPA's `index.html` is served without a file extension on all non-API routes, so Cloudflare will not cache it by default without a rule (see below).

6. **Web Console (origin-down resilience)**: The origin sets `Cache-Control: public, max-age=60, stale-while-revalidate=3600, stale-if-error=86400` on all SPA responses (HTML and static files). Add a cache rule to let Cloudflare respect these headers for the HTML shell:
   - **When**: Hostname equals the domain **AND** URI Path does not start with `/api/` **AND** URI Path does not start with `/c/` **AND** URI Path does not start with `/assets/`
   - **Then**: **Eligible for cache**, **Edge TTL** = **Respect origin**
   - This keeps `index.html` fresh (60 s browser TTL) during normal operation, but allows Cloudflare to serve a stale copy for up to 24 hours (`stale-if-error`) when the origin is unreachable — making the full web console available from cache during outages. Hashed `/assets/` files are already cached by the rule above.

7. **Rate limit** (optional): `/c/` URLs need no API key, and keep working after a key is deleted or the free key is turned off (see [Architecture → CDN caching](architecture.md#cdn-caching)). The origin limits requests per IP. To be stricter, add a rate limiting rule in Cloudflare for URI Path starts with `/c/`.

8. **Browser TTL** (optional): Under **Caching > Configuration**, set **Browser Cache TTL** to **Respect Existing Headers** so the origin's `Cache-Control` headers are passed through to clients.

### Images in the admin pages

With `EXTERNAL_CACHE_ONLY` the server has no image files, so the admin pages show the CDN's copy of an image that is no longer in memory, both as a thumbnail and when opened. If the CDN has none, the server renders the image again. Browsing the image lists can thus use your TMDB and ratings API quotas. To get the CDN's copies:

- Open the admin pages through the CDN's hostname. On any other address (such as the server's IP) they can't reach the CDN, and the server renders each image instead.
- With a CDN other than Cloudflare, check that it sends the `Age` header with cached responses. The admin pages need it to recognise a copy from before a purge.

Purging in the admin pages does not purge Cloudflare. To remove its copies as well, use **Caching > Configuration > Purge Cache** in the Cloudflare dashboard.

### CDN statistics

The server doesn't see the requests that Cloudflare answers from its cache. It can fetch their number from Cloudflare once an hour and add it to the usage figures on the **Stats** page. This is optional. Cloudflare offers this data on all plans, including Free.

**The figures need `ENABLE_CDN_REDIRECTS`.** Only requests for `/c/` addresses are counted, and clients are only sent to those when it is on.

1. **Zone ID**: In the Cloudflare dashboard, select your domain. On its **Overview** page, copy the **Zone ID** from the **API** section near the bottom.

2. **API token**: Create one that can only read the analytics of this one zone. [Cloudflare's guide](https://developers.cloudflare.com/fundamentals/api/get-started/create-token/) has the current steps:
   - Select your profile icon, then **Settings**. Go to **User settings > API credentials > API tokens** and select **Create token**.
   - Select **Start from scratch**, then **Start with a Zone policy**. As its scope, choose only your domain.
   - For **Analytics**, select **Read**. Add no other permission.
   - Under **Token expiration**, note that the figures stop updating when the token expires.
   - Select **Continue to summary**, then **Create token**. Copy the token, as Cloudflare shows it only once.

   Older versions of the dashboard list this permission as **Zone > Analytics > Read**, and the scope under **Zone Resources**.

3. **Settings**: Set both variables in `.env`. The repository's `docker-compose.yml` passes them on. If your compose file lists its variables, like the one [above](#reverse-proxy-with-caddy), add them there too.

   ```env
   CLOUDFLARE_ZONE_ID=your_zone_id
   CLOUDFLARE_ANALYTICS_TOKEN=your_api_token
   ```

4. **Restart** the server. With Docker Compose, run `docker compose up -d`, as `docker compose restart` does not pick up new variables.

The **Usage** section of the **Stats** page then includes the requests that the CDN answered, leaves redirects to `/c/` addresses out of the total so that no view counts twice, shows the hit rate of the CDN and the server together, and has the bandwidth of the CDN. The last day appears first, usually within a minute. Older days follow, about 10 per minute, as far back as Cloudflare still has them and up to 90 days. The server asks Cloudflare how far back that is. Since [October 2026](https://developers.cloudflare.com/changelog/post/2026-10-02-30-days-analytics-on-every-plan/) it is at least 31 days on the Free and Pro plans. The server keeps what it has fetched for 90 days, so the history grows beyond Cloudflare's.

Good to know:

- Only the CDN's part comes from Cloudflare. It is approximate, and lacks the current hour. Whatever reaches the server is still counted by the server, exactly. See [Architecture → CDN requests](architecture.md#cdn-requests) for the details
- All `/c/` image addresses in the zone count. With several OpenPosterDB instances in one zone, each one shows the CDN's requests of all of them, also if they have different hostnames
- If you change `CLOUDFLARE_ZONE_ID`, the CDN's figures of the old zone stay until they are 90 days old. Only those of the last 24 hours are replaced
- If you restrict the server's outbound traffic, allow HTTPS to `api.cloudflare.com`

**Troubleshooting.** If fetching fails, the Usage section shows one of these messages. The server's log has Cloudflare's own words, on a line with `failed to fetch CDN statistics`. The server tries again every 10 minutes and keeps the figures it has. Images and the server's own counts are not affected.

| Message | What to do |
|---|---|
| Cloudflare refused the API token. | The token is wrong, expired or deleted. Check `CLOUDFLARE_ANALYTICS_TOKEN`, then restart |
| The API token may not read this zone's analytics. | Give the token **Analytics Read** for the zone in `CLOUDFLARE_ZONE_ID`. An edited token keeps its value, so no restart is needed |
| Cloudflare could not find the zone. | Check `CLOUDFLARE_ZONE_ID`, then restart. It is the ID of the zone, not of the account. The token has to cover this zone |
| Cloudflare does not offer CDN figures for this zone. | The zone has no access to the data that the server asks for |
| Cloudflare is limiting requests for CDN figures. | Wait. Other tools that use the same Cloudflare user's tokens share the limit |
| Could not reach Cloudflare. | Check that the server can connect to `api.cloudflare.com`. Cloudflare may also have a problem of its own |
| Cloudflare gave an unexpected answer. | See the log |

If there is no message:

- **Nothing about the CDN**, and a note that its requests are not counted: One of the variables is missing. The log then has a warning if the other one is set. Neither being set is normal and not logged as a warning
- **The CDN has not answered any requests from its cache yet**: Check that `ENABLE_CDN_REDIRECTS` is on, that there is a [cache rule](#cloudflare-configuration) for `/c/`, that the domain is proxied by Cloudflare (orange cloud), and that clients use this domain. New requests take up to an hour and a quarter to appear
- **Few requests from the CDN**: Check the [cache rule](#cloudflare-configuration) for `/c/`

### How the CDN flow works

```
Client → Cloudflare edge
  → /{api_key}/imdb/poster-default/tt1234567.jpg
  → Origin validates API key, returns 302 → /c/{hash}/imdb/poster-default/tt1234567.jpg
  → Cloudflare follows redirect internally (or client follows it)
  → /c/{hash}/... → Cache HIT at edge (served from Cloudflare)
     or Cache MISS → Origin renders image → Cloudflare caches it → Response
```

After the first request, all users with the same settings get the cached image directly from Cloudflare's edge — the origin is not hit.
