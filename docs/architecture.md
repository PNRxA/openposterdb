# Architecture

Internal reference for how OpenPosterDB caches and renders images. You don't need any of this to self-host — it's here for contributors and anyone debugging cache behaviour.

- [Tech stack](#tech-stack)
- [Cache architecture](#cache-architecture)
- [Clearing the cache](#clearing-the-cache)
- [Statistics](#statistics)

## Tech stack

- **API**: Rust, Axum, SeaORM + SQLite, image/imageproc for rendering
- **Web**: Vue 3, TypeScript, Tailwind CSS, Vite

## Cache architecture

Images are cached in three layers: in-memory (moka), filesystem, and SQLite metadata. Cache keys encode all the settings that affect the rendered output so that different configurations produce separate cached files.

### Filesystem layout

```
{CACHE_DIR}/
├── base/
│   ├── posters/{tmdb_size}/  # Raw TMDB poster downloads (grouped by CDN size: w500, w780, original)
│   └── fanart/           # Raw fanart.tv downloads ({fanart_id}.{ext})
├── posters/{id_type}/    # Rendered poster JPEGs
├── logos/{id_type}/       # Rendered logo PNGs
├── backdrops/{id_type}/   # Rendered backdrop JPEGs
├── episodes/{id_type}/   # Rendered episode JPEGs
└── preview/{subdir}/      # Preview images for the settings UI
```

### Cache key format

Cache keys uniquely identify a rendered image. They are used as keys in the in-memory cache and stored in the `image_meta` SQLite table.

**Poster:**
```
{id_type}/{id_value}{ratings_suffix}{pos_suffix}{style_suffix}{label_suffix}{direction_suffix}{badge_size_suffix}{shape_suffix}{background_suffix}{font_size_suffix}{split_suffix}{fit_suffix}{size_suffix}
```

**Fanart poster:**
```
{id_type}/{id_value}{variant}{ratings_suffix}{pos_suffix}{style_suffix}{label_suffix}{direction_suffix}{badge_size_suffix}{shape_suffix}{background_suffix}{font_size_suffix}{split_suffix}{fit_suffix}{size_suffix}
```

**Logo:**
```
{id_type}/{id_value}{kind_prefix}{variant}{ratings_suffix}{style_suffix}{label_suffix}{badge_size_suffix}{shape_suffix}{background_suffix}{font_size_suffix}{size_suffix}
```

**Backdrop:**
```
{id_type}/{id_value}{kind_prefix}{variant}{ratings_suffix}{pos_suffix}{style_suffix}{label_suffix}{direction_suffix}{badge_size_suffix}{shape_suffix}{background_suffix}{font_size_suffix}{edge_inset_suffix}{size_suffix}
```

### Suffix reference

| Suffix | Format | Example | Description |
|---|---|---|---|
| Ratings | `@{chars}` | `@mil` | Single-char per source, no commas (`m`=MAL, `i`=IMDb, `l`=Letterboxd, `r`=RT, `a`=RT Audience, `c`=Metacritic, `t`=TMDB, `k`=Trakt, `d`=MDBList score, `e`=Roger Ebert) |
| Position | `.p{pos}` | `.pbc`, `.pl` | Poster badge position (`bc`, `tc`, `l`, `r`, `tl`, `tr`, `bl`, `br`) |
| Badge style | `.s{style}` | `.sh`, `.sv` | `h` = horizontal, `v` = vertical |
| Label style | `.l{style}` | `.lt`, `.li`, `.lo` | `t` = text labels, `i` = icon labels, `o` = official provider logos |
| Badge direction | `.d{dir}` | `.dh`, `.dv` | `h` = horizontal, `v` = vertical (resolved from `d` = default) |
| Badge size | `.b{size}` | `.bm`, `.bxl` | `xs` = extra-small, `s` = small, `m` = medium (default), `l` = large, `xl` = extra-large |
| Badge shape | `.sh{shape}` | `.shr`, `.shp` | `r` = rounded (default), `p` = pill (the `sh` prefix distinguishes it from the `.s{style}` token above) |
| Badge background | `.bg{bg}` | `.bgd`, `.bgn` | `d` = default, `k` = dark, `t` = transparent, `n` = none |
| Font size | `.t{size}` | `.tl`, `.txl` | Rating text size: `xs`, `s`, `l`, `xl` — `m` (default) emits no token, so cache keys from before the setting existed stay valid |
| Split (poster) | `.x1` | `.x1` | Poster badges split onto opposite sides; only present when enabled |
| Poster fit | `.f{fit}` | `.fc`, `.fp`, `.fb` | `c` = cover, `p` = pad, `b` = blur — `native` (default) emits no token |
| Edge inset (backdrop) | `.eh{n}` / `.ev{n}` | `.eh8`, `.ev3` | Backdrop ratings inset from the edge by `n`% — `eh` horizontal, `ev` vertical; only the position-relevant axis, only when non-zero |
| Image size | `.z{size}` | `.zm`, `.zl` | `s` = small, `m` = medium (default), `l` = large, `vl` = very-large |

### Image kind prefixes

Logos, backdrops, and episodes include a kind prefix in their cache keys to distinguish them from posters:

| Kind | Prefix |
|---|---|
| Poster | *(none)* |
| Logo | `_l` |
| Backdrop | `_b` |
| Episode | `_e` |

### Source variant markers

Logos and backdrops include a source marker (`_t` for TMDB, `_f` for Fanart.tv) to distinguish images from different sources. Posters use a separate variant scheme — the default case (English, non-textless) has no marker for backward compatibility:

| Image type | Variant | Marker | Description |
|---|---|---|---|
| Poster | TMDB default | *(none)* | Default English poster from TMDB (backward-compatible) |
| Poster | TMDB language | `_t_{lang}` | Language-specific TMDB poster (e.g. `_t_de`) |
| Poster | TMDB textless | `_t_tl` | Textless TMDB poster |
| Poster | Fanart textless | `_f_tl` | Fanart image with no text overlay |
| Poster | Fanart language | `_f_{lang}` | Fanart image matching language (e.g. `_f_en`) |
| Poster | Fanart fallback | `_f_fallback` + TMDB variant (e.g. `_f_fallback_t_de`) | Fanart preferred, but TMDB art was used (fanart had no match or was unreachable). Served from cache without contacting fanart; fanart is retried in the background |
| Logo/Backdrop | TMDB | `_t` or `_t_{lang}` | Image sourced from TMDB |
| Logo/Backdrop | Fanart | `_f` or `_f_{lang}` | Image sourced from Fanart.tv |
| *(negative)* | Textless miss | `_f_tl_neg` | No textless fanart image available (in memory, 1 h) |
| *(negative)* | Language miss | `_f_{lang}_neg` | No fanart image for this language (in memory, 1 h). Also set for a series with no TVDB id — fanart.tv keys TV art by TVDB id, so it is never queried with the TMDB id |
| *(negative)* | Fanart failure | `_f_err` | Fanart unreachable / download failed or timed out, or the TMDB lookup of a series' TVDB id failed (in memory, 5 min). A permanent 4xx on the asset (e.g. 404) counts as a language miss instead. While set, stale fanart renders are kept rather than refreshed |

### Database values

The `image_meta` table tracks metadata for cached images:

| Field | Short Value | Meaning |
|---|---|---|
| `image_type` | `p` | Poster |
| `image_type` | `l` | Logo |
| `image_type` | `b` | Backdrop |
| `image_type` | `e` | Episode |

### Settings short values

Settings are stored as short single-character or two-character codes:

| Setting | Values | Meaning |
|---|---|---|
| `image_source` | `t`, `f` | TMDB, Fanart.tv |
| `badge_style` | `h`, `v` | Horizontal, Vertical |
| `label_style` | `t`, `i`, `o` | Text, Icon, Official |
| `badge_direction` | `d`, `h`, `v` | Default (auto-resolved by position), Horizontal, Vertical |
| `badge_size` | `xs`, `s`, `m`, `l`, `xl` | Extra-small (0.5×), Small (0.75×), Medium (1.0×), Large (1.25×), Extra-large (1.5×) |
| `badge_shape` | `r`, `p` | Rounded (default), Pill |
| `badge_background` | `d`, `k`, `t`, `n` | Default (coloured label + dark value), Dark, Transparent, None |
| `font_size` | `xs`, `s`, `m`, `l`, `xl` | Rating text size, on top of the badge size: Extra-small (0.75×), Small (0.875×), Medium (1.0×, default), Large (1.25×), Extra-large (1.5×) |
| `position` | `bc`, `tc`, `l`, `r`, `tl`, `tr`, `bl`, `br` | Bottom-center, Top-center, Left, Right, corners |

### Example cache keys

```
# TMDB poster, 3 ratings (MAL, IMDb, Letterboxd), bottom-center, horizontal badges, official labels, horizontal direction, medium badge size, medium image
imdb/tt0111161@mil.pbc.sh.lo.dh.bm.zm

# Same poster at large image size with large badge size
imdb/tt0111161@mil.pbc.sh.lo.dh.bl.zl

# Fanart textless poster
imdb/tt0111161_f_tl@mil.pbc.sh.lo.dh.bm.zm

# Logo from TMDB with English language, 3 ratings, horizontal badges, text labels
imdb/tt0111161_l_t_en@mil.sh.lt.bm.zm

# Logo from Fanart.tv with English language
imdb/tt0111161_l_f_en@mil.sh.lt.bm.zm

# Backdrop from TMDB with top-right position, vertical direction, vertical badges, official labels, extra-large badge size, large image
imdb/tt0111161_b_t@mil.ptr.sv.lo.dv.bxl.zl

# Episode with 1 rating, top-right position, vertical direction, vertical badges, official labels, medium badge size, blur enabled
imdb/tt0959621_e@i.ptr.sv.lo.dv.bm.blur.zm
```

### Cross-ID cache

When a poster is generated via one ID type (e.g. IMDB), the rendered image is also written to the filesystem cache under all resolved alternate IDs (TMDB, TVDB). This avoids redundant image generation when the same content is requested via different ID types.

- Alternate IDs are determined from the moka-cached `ResolvedId`, plus any IDs in MDBList's ratings response (no extra API calls)
- A movie's TVDB ID from MDBList is not used. TVDB numbers movies and series separately, so the copy could be served for an unrelated series, and TMDB usually can't look a movie up by its TVDB ID
- Writes are best-effort and parallelized — errors are logged but not propagated
- Only the filesystem cache and DB metadata are populated; the in-memory cache is not — alternate keys get promoted to memory on their first actual request
- Applies to all image types: posters, logos, and backdrops
- Skipped with `EXTERNAL_CACHE_ONLY`, where there are no files to share. Each ID is rendered when it is requested

### Staleness and background refresh

Cache entries are checked for staleness based on the film's release date:
- **Unreleased / unknown**: uses `RATINGS_STALE_SECS` (default 24h)
- **Recent films**: `RATINGS_STALE_SECS` plus a quarter of the film's age. With the defaults that is about 3 days a week after release, 8.5 days after a month, 46 days after six months and 92 days just before a year
- **Old films** (age > `RATINGS_MAX_AGE_SECS`): never stale (ratings are stable). An image keeps the ratings it was made with if it was made shortly before this age (from about nine months after release by default), or wasn't requested after it went stale

When a stale entry is served, a background refresh is spawned to regenerate it without blocking the response. Request coalescing ensures concurrent requests for the same image share a single generation task.

The in-memory cache keeps each image's release date next to its bytes, so a memory hit normally needs no database or disk access. An entry last checked more than a minute ago re-reads the date from `image_meta` and compares the file's modification time (not with `EXTERNAL_CACHE_ONLY`, where there is no file to check).

The `available_ratings` row is not rewritten when the same sources and release date were already stored within the last 10 minutes (or `RATINGS_STALE_SECS`, if shorter), so its `updated_at` can lag by that much.

When a ratings provider fails (quota used up, server error, timeout), the badges it supplies are missing from the result. If the title's `available_ratings` row, whatever its age, lists a source that is missing now, the existing image is kept:

- A background refresh stops before rendering. The image, its `image_meta` row and the `available_ratings` row stay as they are
- A request that had to look up the ratings again, because the row had expired, serves the image made with the stored sources. If there is none, it renders one with the ratings it has, under the cache key for those badges
- Ratings are kept in memory for 30 minutes, also after a failure. The first staleness check or lookup after that asks the providers again
- When Trakt answers 429, no title is looked up there until the time in its `Retry-After` header has passed (a minute if it keeps answering 429 without one). A lookup waits if that is within two seconds. Otherwise it is skipped, and Trakt counts as failed for that title

If the title itself can't be looked up because TMDB is failing, a request with an expired row is likewise served the image made with the stored sources, or gets an error if there is none (or if fanart.tv is the preferred poster source).

A provider that doesn't have the title (404) hasn't failed, so its badges do go away. Posters with fanart.tv as the preferred source are always looked up by the badges available now. During a failure they show fewer badges, but the complete image stays on disk and is used again afterwards.

### CDN caching

When `ENABLE_CDN_REDIRECTS=true`, authenticated poster requests (`/{api_key}/...`) return a **302 redirect** to a content-addressed URL (`/c/{settings_hash}/...`) instead of serving the image directly. This is designed for deployments behind Cloudflare or another CDN:

1. The app computes a 32-character hex hash from the user's effective settings (ratings order, badge style, position, etc.)
2. The original endpoint validates the API key, then redirects to `/c/{hash}/{id_type}/poster-default/{id_value}.jpg`
3. The `/c/` endpoint serves the image with a dynamic `Cache-Control` TTL based on the film's age (see below)
4. The CDN caches by the `/c/` URL — all users with identical settings share one cache entry

**Why this helps:** Without redirects, the CDN caches by the full URL including the API key, so two users requesting the same poster with the same settings produce two separate cache entries. With redirects, they share one.

**When to enable:** Only when a CDN sits in front of the origin. Without a CDN, the redirect is an extra round-trip to the same server for no benefit.

The redirect response uses `Cache-Control: public, max-age=300, stale-while-revalidate=3600` so the CDN caches the redirect at the edge. The cache is keyed by the full URL (which includes the API key), so one user's cached redirect is never served to another. The `stale-while-revalidate` directive allows the edge to keep serving the cached redirect for up to an hour while the origin is unreachable. The `/c/` image response uses a dynamic `Cache-Control` TTL that scales with the film's age — the same staleness logic used for internal cache revalidation:

| Film age | `max-age` | Why |
|---|---|---|
| Unreleased / unknown | `RATINGS_STALE_SECS` (default 1 day) | Ratings are volatile, may change daily |
| Recently released | `RATINGS_STALE_SECS` plus a quarter of the film's age (1 to about 92 days by default) | Ratings stabilize over time |
| Older than `RATINGS_MAX_AGE_SECS` (default 1 year) | 1 year | Ratings are settled |

The `stale-while-revalidate` directive is set to 7x the `max-age`, so CDN edge nodes can serve slightly stale content while revalidating in the background. When the CDN revalidates an image that is stale at the origin too, it gets the old image and keeps it for another `max-age`, while the origin makes the new one. So behind a CDN, ratings can be older than the interval above, up to about twice as old for titles requested all the time. The `/c/` routes are rate-limited by IP.

**Settings behind a hash:** The origin keeps the settings hash → settings mapping in memory for 5 minutes. When a `/c/` request is answered with an image, the settings are also stored in the `cdn_settings` table, and the image's `image_meta` row refers to them. So a `/c/` URL that has served an image keeps working at the origin after those 5 minutes and after a restart. Details:

- The table has a row per hash and form of the URL (with or without file extension and `imageSize`), which makes it possible to rebuild the exact URL that the CDN has cached
- Recording happens in the background, once each time an image enters memory. A request for an image in memory needs no database access, except one read of the settings when their hash is no longer in memory (at most once per hash every 5 minutes). A redirect or an error records nothing
- A hash the origin doesn't know gets a `404` cached for only 60 seconds, because the next redirect can make it known. Other errors are cached for an hour. If the database can't be read, the answer is an uncached `503`
- A daily cleanup (sooner if many were added) removes settings that no image refers to: those unused for 90 days, and all but the 10,000 most recently used

**`/c/` URLs need no API key.** Anyone who knows a hash can request any title with those settings. Because the settings are stored, this keeps working after the API key is deleted or the free key is turned off (without stored settings it stopped at most 5 minutes after the last redirect with them). The origin limits `/c/` requests per IP. If that isn't enough, add a rate limit for `/c/` at the CDN.

### External cache only

When `EXTERNAL_CACHE_ONLY=true`, the server skips image file writes to disk (rendered posters and base source images from TMDB/Fanart.tv). This is useful when deployed behind a CDN like Cloudflare that caches responses at the edge.

- The in-memory (moka) cache still handles short-term request deduplication
- Request coalescing still prevents duplicate generation for concurrent requests
- The cache directory is not created on startup
- Filesystem reads naturally return misses (no files on disk), so every request either hits the in-memory cache or regenerates the image
- The admin pages load every image by default, whether it is opened or its thumbnail scrolls into view. They try the server's memory, then the CDN's copy (loaded by the browser from the recorded `/c/` URL), then have the server make the image again from its cache key. This last step stores nothing in the database. The rating values and the artwork can differ from the original, and the preview says so when other rating sources are available, or a fanart poster now uses another kind of artwork. It is not possible for keys that don't record all settings, such as those from older versions
- A request adds a row only for the ID that was requested. Older versions also added rows for the title's other IDs. These stay until they are cleared, and have no address unless that ID was requested too, so their images are made again when shown
- **Browsing the image lists and the dashboard can therefore render images, and use your TMDB, Fanart.tv and ratings API quotas.** Thumbnails of images in memory are small renditions; the others load the full image, at most three at a time. An image made again stays in memory, unless it no longer belongs under its cache key or Fanart.tv failed: then it is made again on each visit
- The admin pages get the CDN's copy only when they are opened through the CDN's hostname. Otherwise the `/c/` request goes straight to the origin, which renders the image. As on a CDN miss, that counts as a normal request and sets the row's *Updated* time. Browsing can therefore move old images to the top of *Recently updated* on the dashboard and of lists sorted by *Updated*
- The CDN must send the `Age` header (Cloudflare does), or a copy from before a purge can't be told from a new one
- Best used together with `ENABLE_CDN_REDIRECTS=true` so the CDN absorbs the vast majority of traffic
- SQLite metadata is **always** written, even with this flag — `image_meta` stores release dates (for CDN TTL computation) and `available_ratings` records which rating sources have data for each movie (so cache keys can be reconstructed without external API calls on cache hits)
- The Docker volume is still required for the SQLite database (`DB_DIR`), even when image caching is fully external

## Clearing the cache

The admin panel can purge cached images without touching the database volume or restarting the container — useful when a poster rendered from a bad source image, when global render settings changed and left orphaned variants behind, or for general cache hygiene.

- **Clear everything** — the **Clear cache** button on the dashboard (and on the **Server** tab of **Settings**) wipes all rendered images, raw downloads, and settings-preview thumbnails on disk, every `image_meta` row, and every in-memory image cache (including the settings-preview cache and the upstream TMDB/Fanart.tv image-list and ratings caches). Images regenerate from scratch on the next request, so the first load of each title afterwards is slower. This is the path that guarantees a fully clean re-fetch. The `available_ratings` index is kept unless you tick **Also clear the ratings index** (see [below](#keeping-the-ratings-index)). The on-disk wipe is **instant regardless of cache size** — the cache directories are atomically renamed aside and the (potentially slow) recursive delete runs in the background, and an interrupted delete is swept on the next startup.
- **Clear one image type** — the **Clear posters / logos / backdrops / episodes** button at the top of each list view (under **More actions** on phones), or on the **Server** tab of **Settings**, removes all cached images of just that kind (its rendered directory + `image_meta` rows), leaving the other kinds and the shared `available_ratings` index untouched. Like clear-all, the on-disk wipe is staged aside and removed in the background.
- **Purge one title, or one variant** — **Purge** on a row in the poster/logo/backdrop/episode lists (the trash icon, or the row's **⋮** menu on narrower screens) opens a dialog with the two choices below. Purging a selection of rows removes exactly those variants.
  - **Entire title** removes *every* cached variant of that title for that image kind. One title maps to many cache entries (the key encodes ratings, position, style, size, language, …), so this prefix-matches the title id rather than deleting a single key. The files are found through their `image_meta` rows, so this takes milliseconds however many images are cached. A file can lack a row, e.g. when the database was busy or replaced; a background pass over that image kind's directory removes any of these within a few seconds (longer on a slow disk). They are not counted in `files_deleted`. Until they are gone the server treats them as absent, so the next request renders the image anew, and that new file is kept. (After a restart in the meantime, the ones not yet removed are served again; purge the title once more.)
  - **This variant** removes only the single rendered entry the row represents (one exact cache key), leaving the title's other variants and its shared `available_ratings` index untouched.

Each purge clears the relevant layers consistently: the in-memory render caches, the rendered files on disk, and the SQLite metadata (`image_meta`, and when purging an entire title also its `available_ratings` row, so the next request re-resolves its sources).

Clearing everything or one image type deletes the rows in short batches, so that image requests can still write to the database meanwhile. With millions of images the request can take a minute or more, but the clear completes even if the client disconnects. Images re-rendered during the clear keep their rows.

A per-title purge is scoped to **rendered output**. A couple of things it deliberately does not reach, because they self-heal:

- **Upstream source caches** (the TMDB/Fanart.tv image lists and aggregated ratings) are keyed by the resolved TMDB id and expire on their own short TTL (~30–60 min). A re-render right after a per-title purge may briefly reuse them, so for an immediate clean re-fetch of changed upstream art/ratings use **Clear cache** instead.
- **Cross-ID copies** — the same title cached under a different id form (e.g. an `imdb` request and a `tmdb` request resolving to the same movie) live under a different `id_type`. A purge targets the id form you pass; purge the title under each of its ids to replace every copy. Don't rely on the alternate copy refreshing by itself: it does so only when requested after it has gone stale, which can take up to about three months (see [Staleness and background refresh](#staleness-and-background-refresh)), and never for titles older than `RATINGS_MAX_AGE_SECS`.

The matching API endpoints (behind the admin auth middleware) are `POST /api/admin/cache/purge` (clear everything, including the `available_ratings` index unless `?ratings_index=false` is given), `DELETE /api/admin/{posters,logos,backdrops,episodes}` (clear one kind), and `DELETE /api/admin/{posters,logos,backdrops,episodes}/{id_type}/{id_value}` (purge one title — or a single variant with `?scope=variant`, in which case `{id_value}` is the full cache value rather than the bare title id).

Under `EXTERNAL_CACHE_ONLY`, there are no files on disk to remove and the CDN's cached copies cannot be purged from here, so a purge clears only the in-memory caches and SQLite metadata. The admin UI surfaces this as a partial purge. OpenPosterDB does not purge Cloudflare through its API: visitors get the CDN's copy until it expires or you purge it at the CDN. The preview recognises a copy from before the purge by its `Age` header, and shows a newly made image instead. The stored `/c/` settings are kept, as visitors still hold those URLs.

### Keeping the ratings index

The `available_ratings` index records which rating sources each title has. After everything is cleared, an image made while a ratings provider is down lacks that provider's badges, whether the index was kept or not. The index decides what the server does afterwards:

- **Kept**: the server knows that badges are missing, and makes the complete image when it is asked for the title again after the provider is back
- **Cleared**: the title is recorded without that provider's sources, so the image counts as complete. The server serves its file until it is refreshed, which never happens for old films (see [Staleness and background refresh](#staleness-and-background-refresh)). With `EXTERNAL_CACHE_ONLY` there is no file, so this only lasts while the image is in memory

The index does not protect the copies of a CDN. If the CDN asks for an image during the outage, it gets the incomplete one with the usual `max-age` (see [CDN caching](#cdn-caching)), and can keep it for up to a year for old films, even if the server has a complete one by then. So avoid clearing everything while a ratings provider is down. If it happened, purge the affected images at the CDN once the provider is back.

The ratings themselves are fetched again either way. Clear the index too if it lists sources that titles no longer have, or to start from nothing.

## Statistics

The admin pages show the usage history, which is counted as it happens, and figures about the images that are cached now. The usage history can include the requests that Cloudflare's CDN answered. The endpoints are described in the [API reference](api.md#stats).

### Usage history

The server counts image requests by how they were answered (from the cache, rendered, redirected, client or server error), renders in the background, and calls to TMDB, Fanart.tv and the ratings providers. The counts are kept per hour, for 90 days, in three tables:

| Table | One row per hour and | Counts |
|---|---|---|
| `usage_images` | image type | Requests by outcome, background renders |
| `usage_api_keys` | API key (`0` is the free key) | Requests |
| `usage_upstream` | service | Calls, and how many of them failed |

- **Requests served by a CDN never reach the server, so it can't count them.** Behind a CDN its counts show the load on the server, not what visitors requested. The rest can be [fetched from Cloudflare](#cdn-requests)
- A redirect to a `/c/` address and the request it leads to count separately, also if the CDN answers the second one. With the CDN statistics set up, the **Stats** page leaves redirects out of [its totals](#cdn-requests)
- **The history starts when you upgrade** to a version that has it. Nothing earlier can be reconstructed
- No titles, IP addresses or other details of a request are recorded. A request without a valid key only adds to the totals, and so does one refused before its key was looked up (e.g. by the rate limiter, or for an invalid `imageSize`). `/c/` requests have no key
- A request counts as rendered if it had to wait for its image to be made, even if several requests waited for the same render. Serving a stale image counts as a cache hit, and the refresh it starts as a background render once the new image is made
- A request that the client cancels before it is answered is not counted
- What admins do in the admin pages (previews, fetching, making an image again) is not counted as requests or renders, but the upstream calls it takes are. The exception is fetching an image that is cached but stale: the refresh this starts counts as a background render. Every attempt counts as a call, retries included, but not a lookup that is skipped while Trakt is paused
- Clearing the cache keeps the history. Deleting an API key removes it from the list of keys, but its requests stay in the totals

Counting only touches memory. The counts are added to the database once a minute, in one short transaction, and again on shutdown: when the signal arrives, and once the last requests are done. A crash loses up to a minute. If saving fails, the counts are kept and saved the next time. Rows older than 90 days are deleted at startup and every 6 hours.

### CDN requests

With [`CLOUDFLARE_ZONE_ID` and `CLOUDFLARE_ANALYTICS_TOKEN`](deployment.md#cdn-statistics) set, the server fetches from Cloudflare's GraphQL Analytics API (`httpRequestsAdaptiveGroups`) how many requests for `/c/` addresses its cache answered. The **Stats** page adds them to the server's own counts. Without the variables, Cloudflare is never contacted.

**Only what the server can't see comes from Cloudflare**: requests with the cache status `hit`, `stale` or `updating`, for which the visitor got the cached copy without waiting for the server, and the bytes sent for them. What Cloudflare says about any others is ignored. They either reached the server, which has counted them exactly, or Cloudflare answered them itself, e.g. because it blocked them.

The table `usage_cdn` has a row per hour and image type, with the number of hits and bytes. Every fetched hour has a row for all four types, even if there were no hits. So an hour without rows was never fetched, rather than quiet. Fetching an hour again replaces its rows. Rows are deleted after 90 days, with the rest of the history.

**Fetching** happens in a background task, never while a request waits for it. The admin page only reads the table.

- It runs at startup and then hourly, at 15 minutes past, which gives Cloudflare time to complete the counts of the last hour. After a failure it runs again in 10 minutes
- Each run first asks Cloudflare for the zone's limits: how far back it has data, and how much time one query may cover
- The last 24 hours are always fetched again and replaced, as Cloudflare still changes recent counts
- Then follow older hours that are missing, newest first: those from before the first run (the backfill), and gaps from when the server was off. Hours that were last fetched less than a day after they began are fetched again too. It goes back as far as Cloudflare does, up to 90 days
- A query covers up to 24 hours. There is a pause of 6 seconds between queries, to stay below Cloudflare's rate limit. Backfilling 90 days thus takes about 10 minutes
- Each window is saved as it arrives, and is kept if a later one fails

**The total** on the page is the CDN's hits plus the requests that reached the server, without its redirects. Otherwise an image that is requested by its original address and then delivered by the CDN would count as two: the server's redirect and the CDN's hit.

- Redirects are left out as soon as both variables are set, even if there are no figures from Cloudflare yet or fetching them fails. Without the variables they are part of the total
- The charts still show redirects, at the end of each bar and marked as not in the total
- The share of each API key is still of all requests that reached the server, redirects included, as most requests with a key are answered with one
- The API returns the server's counts unchanged: `requests` always includes `redirects`

**The combined hit rate** is the share of delivered images that nobody had to wait for a render of:

```
(CDN hits + server hits) / (CDN hits + server hits + server renders)
```

- Redirects and errors on the server are left out, as in the server's own hit rate
- Only hours that both sides know are used. They have to be fetched from Cloudflare, not be older than the first hour with CDN hits, and be later than the first hour that the server counted. In that first hour the server usually began counting partway, so the CDN would have too large a share. The rate can therefore start later than the other figures

**The CDN's part is approximate**, and so are the total and the combined rate. The server's own counts stay exact.

- Cloudflare samples its data. Its counts are estimates scaled up from the sample, so small numbers are the least exact
- With `updating`, Cloudflare also asks the server for a new image in the background. The server counts that request too
- Error answers that Cloudflare has cached count as hits when they are served again
- A request around a full hour can fall into a different hour on each side
- The hits of all instances of OpenPosterDB in the zone are added together, but the rest is only of this server. With several instances, the total and the combined rate describe neither one of them nor all

**Privacy:** The original image addresses contain API keys. The queries therefore filter on patterns of `/c/` addresses only (such as `/c/%/poster-default/%`), one per image type. They never ask for the path itself, so Cloudflare sends back nothing but counts by hour and cache status, and no path is logged or stored. The token is never logged or returned by the API. The API only gives the kind of an error; Cloudflare's message goes to the log.

### Cached images

The figures about the cache are worked out from `image_meta` and `available_ratings` when they are requested, and kept for 5 minutes. After a purge they can therefore be out of date until then. The rows are read through indexes in pages of 2,000, so requests can use the database in between, and nothing is held in memory but the counts.

With `EXTERNAL_CACHE_ONLY`, `image_meta` lists the images that the server has made, not what the CDN still has, and hits are only those from the server's memory. The **Stats** page words its figures accordingly.

- Settings are read from the [cache keys](#cache-key-format). Keys from older versions that don't record all settings only count by ID type
- The number of images per day covers the images that are still cached, by when they were first cached and last rendered
- Decades and rating sources come from `available_ratings`, which has a row per title and ID form. A title requested by both its IMDb and its TMDB ID counts twice, and one only ever rendered without ratings doesn't count
