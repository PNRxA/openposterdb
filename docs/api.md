# API Reference

OpenPosterDB is a drop-in replacement for [RPDB](https://ratingposterdb.com) — use `http://localhost:3000` (or your instance URL) as the base URL in place of `https://api.ratingposterdb.com`.

- [Endpoints](#endpoints)
- [Common parameters](#common-parameters)
- [Image sizes](#image-sizes)
- [Admin: cached images](#admin-cached-images)

## Endpoints

### Poster

```
GET /{api_key}/{id_type}/poster-default/{id_value}.jpg
```

- Returns JPEG with rating badges overlaid on the poster
- Uses TMDB (default) or Fanart.tv as the poster source

### Logo

```
GET /{api_key}/{id_type}/logo-default/{id_value}.png
```

- Returns transparent PNG with rating badges stacked below the logo
- Uses TMDB (default) or Fanart.tv as the image source
- SVG logos on TMDB are fetched as TMDB's own PNG rendition

### Backdrop

```
GET /{api_key}/{id_type}/backdrop-default/{id_value}.jpg
```

- Returns JPEG with rating badges overlaid on the backdrop (configurable position and direction)
- Uses TMDB (default) or Fanart.tv as the image source

### Episode

```
GET /{api_key}/{id_type}/episode-default/{id_value}.jpg
```

- Returns JPEG with per-episode ratings on an episode still image (landscape)
- Falls back to the series poster when no episode still is available
- Supports episode IMDb IDs (e.g. `tt0959621`), TMDB episode format (`episode-1396-S1E1`), TVDB episode IDs, and series-level ID + season/episode for all ID types (e.g. `episode-tt14786934-S1E1` for IMDb, `episode-81189-S3E5` for TVDB)
- TVDB series and episode IDs share numbers, so a bare TVDB ID can match both; this endpoint uses the episode match. An ID that matches only a series or movie returns `400` (use the poster endpoint instead)
- Dedicated episode settings: position, direction, badge style/size, label style, ratings limit
- `?blur=true` applies Gaussian blur for spoiler protection (badges remain sharp)
- IMDB episode ratings require an OMDb API key (MDBList does not support episode-level ratings)

### Key validation

```
GET /{api_key}/isValid
```

- Returns `200 OK` if the API key is valid, `401 Unauthorized` otherwise
- Compatible with RPDB integrations that validate keys before use

Management endpoints (auth, keys, settings) are under `/api/` and return JSON. The ones for browsing the image cache are described under [Admin: cached images](#admin-cached-images).

## Common parameters

- `id_type`: `imdb`, `tmdb`, `tvdb`
- `id_value`: e.g. `tt1234567`, `movie-123`, `series-456`, `episode-1396-S1E1`. Episode IMDb IDs (e.g. `tt0959621`), TVDB episode IDs, and series-level IDs with season/episode (e.g. `episode-tt14786934-S1E1`, `episode-81189-S3E5`) are also supported. On the poster, logo and backdrop endpoints a bare TVDB ID is treated as a series (or movie) ID first, and only as an episode ID (resolved to its parent series) when nothing else matches; the episode endpoint treats it as an episode ID first
- `?fallback=true`: accepted for RPDB plugin compatibility but ignored as OPDB falls back to TMDB by default
- `?lang={code}`: override the image language for this request (e.g. `?lang=de` for German, `?lang=pt-BR` for Brazilian Portuguese). Supports regional variants — when a region-specific image exists (e.g. `pt-BR`), it is preferred; otherwise falls back to the base language (`pt`), then English. Logos then fall back to the title's original language (from either source), then to the top-ranked logo in any language, so a logo is only missing when the title has none at all. Applies to posters and logos. Backdrops are language-agnostic and ignore this parameter
- `?imageSize={size}`: control output image dimensions. Available sizes vary by image type (see [Image sizes](#image-sizes))
- `?ratings_limit={0-10}`: maximum number of rating badges to display (0 = no ratings)
- `?ratings_order={keys}`: comma-separated rating source keys controlling display order. Valid keys: `imdb`, `tmdb`, `rt` (RT Critics), `rta` (RT Audience), `mc` (Metacritic), `trakt`, `lb` (Letterboxd), `mal` (MyAnimeList), `mdblist` (MDBList score), `ebert` (Roger Ebert). Example: `?ratings_order=imdb,tmdb,rt`
- `?ratings_exclude={keys}`: comma-separated rating source keys to hide entirely (same valid keys as `ratings_order`). Excluded sources are dropped *before* ordering and limiting, so an excluded source frees its badge slot for the next preferred source rather than leaving a gap. Example: `?ratings_exclude=rt` shows your ratings but never RT Critics
- `?badge_style={h|v|d}`: badge layout — `h` (horizontal), `v` (vertical), `d` (default)
- `?label_style={t|i|o}`: label rendering — `t` (text), `i` (icon), `o` (official provider logos)
- `?badge_size={xs|s|m|l|xl}`: badge scale — extra-small, small, medium, large, extra-large
- `?font_size={xs|s|m|l|xl}`: rating text size — extra-small, small, medium (default), large, extra-large. Scales the rating value (and text labels) independently of `badge_size`, so the numbers can be made bigger without enlarging the icons or padding. Larger text makes badges wider; when a row would no longer fit on the image, badges wrap onto another row instead of being clipped
- `?badge_shape={r|p}`: badge corner shape — `r` (rounded, default), `p` (pill, fully rounded ends). Pills always render as a horizontal icon/label-left, value-right lozenge, even on image types whose default style is vertical (logos, backdrops, episodes)
- `?badge_background={d|k|t|n}`: badge background — `d` (default: source-coloured label + dark value), `k` (dark: uniformly dark), `t` (transparent: semi-transparent so the artwork shows through), `n` (none: no background, label/value drawn directly on the image with a drop shadow)
- `?image_source={t|f}`: image source — `t` (TMDB, default), `f` (Fanart.tv). Applies to all image types. The non-selected source is used as fallback
- `?badge_direction={d|h|v}`: badge stacking direction — `d` (default), `h` (horizontal), `v` (vertical). Applies to poster, backdrop, and episode endpoints
- `?position={bc|tc|l|r|tl|tr|bl|br}`: badge anchor position. Applies to poster, backdrop, and episode endpoints
- `?textless={true|false}`: prefer textless images when available (poster only). Works with both TMDB and Fanart.tv sources
- `?blur={true|false}`: apply Gaussian blur for spoiler protection (episode only). Badges remain sharp over the blurred still image
- `?split={true|false}`: split the badges evenly across two opposite sides of the poster (poster only). The axis follows the badge layout — a vertical layout splits left/right, horizontal rows split top/bottom. With an odd number of badges the configured side gets the extra one (e.g. 4 badges → 2 + 2, 3 badges → 2 + 1)
- `?fit={native|cover|pad|blur}`: how a poster is fit to the standard 2:3 output frame (poster only). `native` (default) keeps the source aspect ratio; `cover` scales to fill 2:3 and center-crops the overflow; `pad` fits the whole poster inside 2:3 with solid black bars; `blur` fits the whole poster inside 2:3 and fills the bars with a blurred, zoomed copy of the poster. The non-native modes guarantee a uniform 2:3 image so downstream apps that place posters in fixed 2:3 containers don't crop the art
- `?edge_inset_x={0-50}` / `?edge_inset_y={0-50}`: inset the backdrop ratings further from the anchored edge, as a percentage of the backdrop's width/height (backdrop only). Useful when a media player crops the backdrop and clips the ratings. `edge_inset_x` only applies to left/right positions and `edge_inset_y` only to top/bottom positions; the inset for a centered axis is ignored. Example: `?position=tr&edge_inset_y=10` nudges top-right ratings down by 10% of the height

Old RPDB parameter names `?poster_source=` and `?fanart_textless=` are accepted as aliases.

**Scope notes:** `textless`, `split`, and `fit` are poster-only. `blur` is episode-only. `edge_inset_x`/`edge_inset_y` are backdrop-only. `badge_direction` and `position` are silently ignored on logo endpoints. For shared parameters (`ratings_limit`, `badge_style`, `label_style`, `badge_size`, `font_size`, `badge_shape`, `badge_background`, `image_source`), the override is applied to the correct image-type-specific setting (e.g. `?badge_style=h` on the poster endpoint sets `poster_badge_style`, on the logo endpoint sets `logo_badge_style`).

## Image sizes

The `?imageSize=` parameter controls the output dimensions. When omitted, `medium` is used as the default. All badge elements scale proportionally with the image.

**Poster sizes:**

| Size | Dimensions |
|---|---|
| `medium` *(default)* | 580 × 859 |
| `large` | 1280 × 1896 |
| `very-large` / `verylarge` | 2000 × 2962 |

Heights are representative for a standard ~2:3 source under the default `native` fit, which preserves the source aspect ratio (so the exact height varies per poster). The `cover`, `pad`, and `blur` fits instead produce an exact 2:3 frame (580 × 870, 1280 × 1920, 2000 × 3000).

**Logo sizes:**

| Size | Dimensions |
|---|---|
| `medium` *(default)* | 780 × 244 |
| `large` | 1722 × 539 |
| `very-large` / `verylarge` | 2689 × 841 |

**Backdrop sizes:**

| Size | Dimensions |
|---|---|
| `small` | 1280 × 720 |
| `medium` *(default)* | 1920 × 1080 |
| `large` | 3840 × 2160 |

**Episode sizes:**

| Size | Dimensions |
|---|---|
| `small` | 480 × 270 |
| `medium` *(default)* | 780 × 439 |
| `large` | 1280 × 720 |
| `very-large` / `verylarge` | 1920 × 1080 |

`small` is only valid for backdrops and episodes — requesting it for posters or logos returns `400 Bad Request`. `verylarge` is accepted as an alias for `very-large` for RPDB compatibility.

## Admin: cached images

These endpoints need an admin session (`Authorization: Bearer {token}`). For purging, see [Clearing the cache](architecture.md#clearing-the-cache).

### List

```
GET /api/admin/{posters|logos|backdrops|episodes}
```

Returns `{ items, total, page, page_size }`. Each item has `cache_key`, `release_date`, `created_at` and `updated_at`. With `EXTERNAL_CACHE_ONLY` it also has `in_memory`: whether the server can show the image without making it again. All parameters are optional and can be combined; `total` counts every image that matches the filters.

- `?page={n}` / `?page_size={1-100}`: defaults `1` and `50`
- `?q={text}`: part of the title ID, case-insensitive, up to 64 characters. Matches only the ID itself (e.g. `tt0111161`, `movie-278`), not the ID type or the render settings in the cache key. `%` and `_` have no special meaning
- `?id_type={imdb|tmdb|tvdb}`
- `?size={small|medium|large|very-large}`: rendered image size. Images cached by versions that predate image sizes have no recorded size and match none of these
- `?updated_within={1|7|30|90}`: updated in the last given number of days
- `?sort={created|updated}`: default `created`
- `?order={asc|desc}`: default `desc`

An unsupported value returns `400 Bad Request`.

### Image

```
GET /api/admin/{posters|episodes}/{id_type}/{cache_value}/image
GET /api/admin/{logos|backdrops}/{id_type}/{cache_value}
```

Returns the cached file. `{id_type}/{cache_value}` is an item's `cache_key`. With `?thumb=true`, returns a rendition at most 360px wide with the same aspect ratio: PNG with transparency for logos, JPEG for the rest. Smaller images are not enlarged. Returns `404` when the file is missing, or when a thumbnail is requested and the file cannot be decoded.

With `EXTERNAL_CACHE_ONLY` there are no files, so this returns the image from memory. If it isn't there, the `404` for the full image says where else to look:

```json
{ "error": "...", "external_cache_only": true, "cdn_url": "/c/{hash}/imdb/poster-default/tt0111161.jpg", "created_at": 1767225600 }
```

`cdn_url` is an address the image was served under for the CDN, or `null` if none is recorded or `ENABLE_CDN_REDIRECTS` is off. It is also `null` when a newer image of the same title has taken over the address, e.g. after a rating source was added. A CDN copy made before `created_at` is older than the row, for example from before a purge.

### Render again

```
POST /api/admin/{posters|logos|backdrops|episodes}/{id_type}/{cache_value}/render
```

Only with `EXTERNAL_CACHE_ONLY`. Makes a listed image again from its cache key and returns it, without changing the database. The `X-Image-Match` header is `exact` if the result belongs under the same cache key (the rating values and the artwork can still differ), or `changed` if other rating sources are available now, or a fanart poster now uses another kind of artwork. Returns `400` when the cache key doesn't record all settings, e.g. from an older version, and `404` when the image isn't listed.

### Stats

```
GET /api/admin/stats
```

Returns the number of cached images (`total_images`, and per type `total_posters`, `total_logos`, `total_backdrops`, `total_episodes`), the number of API keys, and in-memory cache figures.

```
GET /api/admin/stats/cache
```

Figures about the cached images, kept for 5 minutes (`generated_at` says when they were worked out):

- `external_cache_only`: whether the server runs with `EXTERNAL_CACHE_ONLY`. The figures are then about the images it has made and has on record, whether or not the CDN still has them
- `by_kind`: images per type
- `daily`: for each of the last 30 UTC days, how many of the images were `first_cached` and `last_rendered` on it
- `breakdowns`: images by `id_type`, `image_size`, `language` (posters and logos only, except textless Fanart.tv posters), `badge_style` and `image_source` (the preferred one), as `{ "value", "count" }` with the codes that the settings use. `unparsed_images` have a cache key that doesn't record all settings, and only count by `id_type`
- `top_titles`: the 10 titles with the most images
- `decades`, `titles_without_date` and `ratings`: titles by release date, and how many have a rating from each source
- `api_keys`: how many keys were last used within 7 days (`active_7d`), 7 to 30 days ago (`active_30d`), longer ago (`idle`), or never

```
GET /api/admin/stats/usage?range={24h|7d|30d|90d}
```

Image requests, renders and upstream calls over the range (default `7d`), up to about a minute ago. `buckets` are hours for `24h` and UTC days otherwise, ending with the current one. `tracking_since` is the oldest hour with counts, or `null` if there are none yet. `cdn_stats` says whether the [statistics of the CDN](#cdn-statistics) are set up.

`requests` is the sum of `hits` (from memory or disk, or from memory only if `external_cache_only` is `true`), `renders`, `redirects`, `client_errors` and `server_errors`. `background_renders` are refreshes of stale images, not requests. `upstream` has the `calls` to each service, retries included, and how many ended in `errors` (no complete or readable answer, `429`, `5xx`, or a `401` or `403` from an API, which can mean a rejected key or a used-up quota). A `404` is not an error, and neither is a `403` for an image download, as the image may just be missing. `api_keys` lists the 20 busiest keys, where ID `0` is the free key.

Requests that a CDN answers are not counted here, as they never reach the server. See [Usage history](architecture.md#usage-history) for details.

#### CDN statistics

```
GET /api/admin/stats/cdn?range={24h|7d|30d|90d}
```

Requests for `/c/` addresses as counted by Cloudflare, over the range (default `7d`). The answer comes from the database: calling this never contacts Cloudflare. Without `CLOUDFLARE_ZONE_ID` and `CLOUDFLARE_ANALYTICS_TOKEN` it is just `{ "configured": false }`. Otherwise:

```json
{
  "configured": true,
  "range": "7d",
  "bucket_secs": 86400,
  "fetched_at": 1798125300,
  "error": null,
  "backfilling": false,
  "since": 1797400800,
  "until": 1798124400,
  "missing_hours": 0,
  "totals": { "requests": 1200, "hits": 1000, "no_cache": 0, "bytes": 96000000 },
  "buckets": [{ "start": 1797552000, "requests": 150, "hits": 120, "no_cache": 0, "bytes": 12000000 }],
  "by_kind": { "poster": { "requests": 1100, "hits": 930, "no_cache": 0, "bytes": 90000000 } },
  "combined": { "since": 1797552000, "cdn_hits": 1000, "server_hits": 80, "renders": 60 }
}
```

(`buckets` and `by_kind` are shortened here.) Times are Unix timestamps in seconds.

- `bucket_secs`, `buckets`: hours for `24h` and UTC days otherwise, the same as in `stats/usage`
- `fetched_at`: when figures were last saved, or `null` if there are none yet
- `error`: why the last attempt to fetch figures failed, as `{ "kind", "at" }`, or `null` if it succeeded or none has ended since the server started. It also becomes `null` once a new attempt has the newest day and goes on with older hours. What was fetched before is still returned
- `backfilling`: whether older hours are still being fetched, after the newest day
- `since`: the oldest hour with requests, whatever the range, or `null`
- `until`: the end of the newest hour that was fetched, or `null`. Later buckets are zero because nothing is known about them
- `missing_hours`: hours within the range that were never fetched, between `since` and `until`
- `totals`, `buckets` and `by_kind` (`poster`, `logo`, `backdrop`, `episode`) have the same four figures:
  - `requests`: all requests
  - `hits`: those answered from Cloudflare's cache
  - `no_cache`: those that Cloudflare answered itself before looking in its cache, e.g. because it blocked them
  - `bytes`: what Cloudflare sent to visitors, for all requests
- `combined`: images delivered by the CDN and the server together, or `null` if there is no hour that both have counted. `since` is the first hour included. `cdn_hits` are from the CDN's cache, `server_hits` from the server's, and `renders` had to be made

The CDN hit rate is `hits / (requests - no_cache)`. The combined one is `(cdn_hits + server_hits) / (cdn_hits + server_hits + renders)`. See [CDN statistics](architecture.md#cdn-statistics) for the reasons and limits.

| `error.kind` | Meaning |
|---|---|
| `unauthorized` | Cloudflare doesn't accept the token |
| `no_permission` | The token may not read the zone's analytics |
| `zone_not_found` | Cloudflare doesn't know the zone, or not for this token |
| `unavailable` | Cloudflare doesn't offer these figures for the zone |
| `rate_limited` | Too many requests to Cloudflare |
| `unreachable` | No answer, or a `5xx` |
| `unexpected` | Anything else. The server's log has the details |
