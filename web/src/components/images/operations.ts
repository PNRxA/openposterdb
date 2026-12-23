import type { PurgeScope } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import type { ImageRow } from './rows'

export type FetchFn = (idType: string, idValue: string) => Promise<Response>
export type DeleteFn = (idType: string, idValue: string, scope: PurgeScope) => Promise<Response>

/** How many bulk requests run at once. */
export const BULK_CONCURRENCY = 3

/** The server's own message, or just the status: a proxy may answer with a whole HTML page. */
export async function readError(res: Response): Promise<string> {
  const body = await res.json().catch(() => null)
  return body?.error || `Error ${res.status}`
}

export interface RequestProblem {
  error: string
  /** No answer, or one that doesn't tell what was done: the server may have done it, or be doing it still. */
  unknown: boolean
}

/** What is wrong with an answer that is not ok. */
export async function problemOf(res: Response): Promise<RequestProblem> {
  return { error: await readError(res), unknown: res.status >= 500 }
}

/** Run a request; resolves to what went wrong, or null on success. */
async function attempt(request: () => Promise<Response>, fallback: string): Promise<RequestProblem | null> {
  try {
    const res = await request()
    if (!res.ok) return await problemOf(res)
    // The bytes aren't needed; let the connection go.
    res.body?.cancel().catch(() => {})
    return null
  } catch (e) {
    return { error: (e instanceof Error && e.message) || fallback, unknown: true }
  }
}

/** What to show when clearing many images went wrong: that can outlast the connection. */
export function clearProblem({ error, unknown }: RequestProblem): string {
  if (!unknown) return error
  return `${error.replace(/\.$/, '')}. The server may still be clearing. Refresh later to see what is left.`
}

/** Run `fn` over all items, at most `limit` at a time, until `stopped` says otherwise. */
export async function runPool<T>(
  items: readonly T[],
  limit: number,
  fn: (item: T) => Promise<void>,
  stopped: () => boolean = () => false,
): Promise<void> {
  let next = 0
  const worker = async () => {
    while (next < items.length && !stopped()) await fn(items[next++]!)
  }
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker))
}

/**
 * Fetch a title by its ID. The API helpers put the value into the path as is,
 * so anything that isn't URL-safe (typed by hand) has to be encoded here.
 */
export function fetchTitle(fetchFn: FetchFn, idType: string, titleId: string): Promise<Response> {
  return fetchFn(idType, encodeURIComponent(titleId))
}

export interface Title {
  idType: string
  titleId: string
}

export function titlesOf(rows: readonly ImageRow[]): Title[] {
  const seen = new Map<string, Title>()
  for (const { idType, titleId } of rows) seen.set(`${idType}/${titleId}`, { idType, titleId })
  return [...seen.values()]
}

// The server wants "episode-", "movie-" and "series-" in lower case, but takes "tt"
// and S1E2 either way. TMDB IDs need their prefix; bare numbers are rejected.
const FETCHABLE: Record<string, RegExp> = {
  imdb: /^([Tt]{2}\d+|episode-[Tt]{2}\d+-[Ss]\d+[Ee]\d+)$/,
  tmdb: /^((movie|series)-\d+|episode-\d+-[Ss]\d+[Ee]\d+)$/,
  tvdb: /^(\d+|episode-\d+-[Ss]\d+[Ee]\d+)$/,
}

/**
 * Whether the fetch endpoint can resolve this ID. Checked before the purge, so
 * that a row from an older version is not removed with no way to render it again.
 */
export function canRefetch(kind: ImageKind, { idType, titleId }: Title): boolean {
  if (!FETCHABLE[idType]?.test(titleId)) return false
  return !(kind === 'episode' && idType === 'tmdb' && !titleId.startsWith('episode-'))
}

export type RefetchResult =
  | { status: 'done' }
  /** Nothing was changed. */
  | { status: 'purge-failed'; error: string }
  /** The old images may be gone. No new one was made. */
  | { status: 'purge-unknown'; error: string }
  /** The old images are gone and no new one was made. */
  | { status: 'fetch-failed'; error: string }

/** Remove every variant of a title, then render one with the global defaults. */
export async function refetchTitle(deleteFn: DeleteFn, fetchFn: FetchFn, title: Title): Promise<RefetchResult> {
  const purge = await attempt(() => deleteFn(title.idType, title.titleId, 'title'), 'Purge failed')
  if (purge) return { status: purge.unknown ? 'purge-unknown' : 'purge-failed', error: purge.error }
  const fetch = await attempt(() => fetchTitle(fetchFn, title.idType, title.titleId), 'Fetch failed')
  return fetch ? { status: 'fetch-failed', error: fetch.error } : { status: 'done' }
}

/** Remove one exact variant; resolves to an error message, or null on success. */
export async function purgeVariant(deleteFn: DeleteFn, row: ImageRow): Promise<string | null> {
  const problem = await attempt(() => deleteFn(row.idType, row.value, 'variant'), 'Purge failed')
  return problem && (problem.unknown ? `May or may not be purged: ${problem.error}` : problem.error)
}
