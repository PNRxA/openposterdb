# Building from Source

Most self-hosters should use Docker (see the [README](../README.md)). These instructions are for local development or running without Docker.

## Running a release archive

Each [release](https://github.com/PNRxA/openposterdb/releases) after v1.4.3 has archives with the server and the web UI for Linux on x86_64 and arm64. They need glibc 2.36 or newer (Debian 12, Ubuntu 24.04) and CA certificates.

```bash
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf openposterdb-<version>-linux-x86_64.tar.gz
cd openposterdb-<version>-linux-x86_64
cp .env.example .env
# Edit .env — at minimum set TMDB_API_KEY, MDBLIST_API_KEY (or OMDB_API_KEY), and JWT_SECRET,
# and uncomment STATIC_DIR=./web for the web UI
./openposterdb
```

Start it from that folder: `.env`, `web`, `cache` and `db` are looked up there. To update, unpack the new version and move `.env`, `cache` and `db` over.

Then open `http://localhost:3000`. Over plain HTTP, also set `COOKIE_SECURE=false` in `.env`, or login appears broken.

## Requirements to build

- Rust toolchain
- Node.js 20.19+ (for the admin UI)
- A [TMDB API key](https://www.themoviedb.org/settings/api)
- At least one ratings source: [MDBList API key](https://mdblist.com/preferences/) (preferred — covers all 9 rating sources), [OMDb API key](https://www.omdbapi.com/apikey.aspx), or [Trakt Client ID](https://trakt.tv/oauth/applications)
- Optional: [Fanart.tv API key](https://fanart.tv/get-an-api-key/) (enables Fanart.tv as an alternative or preferred image source)

## API

```bash
cd api
cp .env.example .env
# Edit .env — at minimum set TMDB_API_KEY, MDBLIST_API_KEY (or OMDB), and JWT_SECRET
cargo run --release
```

See [Configuration](configuration.md) for the full list of environment variables.

## Web UI

```bash
cd web
npm install
npm run dev        # development
npm run build      # production
```

The web UI will be available at `http://localhost:3000`. On first visit you'll be prompted to create an admin account.

If you access the UI over plain HTTP (no reverse proxy with TLS), add `COOKIE_SECURE=false` to your `.env` — otherwise the browser will silently drop auth cookies and login will appear broken.

## Tech stack

- **API**: Rust, Axum, SeaORM + SQLite, image/imageproc for rendering
- **Web**: Vue 3, TypeScript, Tailwind CSS, Vite

See [Architecture](architecture.md) for how caching and rendering work internally.
