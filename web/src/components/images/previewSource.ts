import { getCdnImage, type ExternalImage } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import { readError } from './operations'
import { encodeKey } from './rows'

/** Where the preview comes from: the server, else the CDN's copy, else made again by the server. */
export type PreviewStep = 'server' | 'cdn' | 'render'

export type PreviewResult = { blob: Blob; from: PreviewStep; note?: string } | { problem: string }

export interface PreviewSource {
  kind: ImageKind
  key: string
  imageFn: (key: string) => Promise<Response>
  renderFn: (key: string) => Promise<Response>
  /** Called before each further step; false when nobody waits for the image any more. */
  begin: (step: PreviewStep) => boolean
}

/** Clocks and whole seconds can differ a little between server and CDN. */
const CLOCK_TOLERANCE = 5

export const notStored = (kind: ImageKind) => `This ${kind} is not stored on the server.`
export const loadFailed = (kind: ImageKind) => `Failed to load ${kind}`

const seconds = (date: string | null) => Date.parse(date ?? '') / 1000

/**
 * Whether the CDN's copy was made before the row. A purge deletes the row, so
 * such a copy is from before a purge. Not known without a Date: then it is not.
 */
export function isOlderThanRow(cdn: Headers, createdAt: number | null, serverDate: string | null): boolean {
  if (createdAt === null) return false
  const date = seconds(cdn.get('Date'))
  const age = parseInt(cdn.get('Age') ?? '', 10)
  // Some CDNs pass on the Date of the original answer, others send the current
  // one. Age counts back from now, which is the later of that and our server's.
  const made = age > 0 ? Math.max(date, seconds(serverDate) || date) - age : date
  return made + CLOCK_TOLERANCE < createdAt
}

/** Undefined when the CDN has nothing to show. */
async function loadFromCdn(
  path: string,
  createdAt: number | null,
  serverDate: string | null,
): Promise<{ blob: Blob } | 'old' | undefined> {
  try {
    const res = await getCdnImage(path)
    // Anything else can come from a proxy or the web app itself, e.g. a page.
    if (!res.ok || !res.headers.get('Content-Type')?.startsWith('image/')) return undefined
    if (isOlderThanRow(res.headers, createdAt, serverDate)) {
      res.body?.cancel().catch(() => {})
      return 'old'
    }
    return { blob: await res.blob() }
  } catch {
    return undefined
  }
}

/** Have the server make the image again. Resolves to null when nobody waits for it any more. */
export async function renderPreview(source: PreviewSource, cdnIsOld = false): Promise<PreviewResult | null> {
  const { kind, key, renderFn, begin } = source
  if (!begin('render')) return null
  try {
    const res = await renderFn(encodeKey(key))
    if (!res.ok) return { problem: await readError(res) }
    const notes = [
      res.headers.get('X-Image-Match') === 'changed'
        ? 'The ratings or artwork have changed since this image was made. This is what the server makes now.'
        : 'Made again just now. Ratings can differ from the copy users get.',
    ]
    if (cdnIsOld) notes.push('The CDN still has the copy from before the purge.')
    return { blob: await res.blob(), from: 'render', note: notes.join(' ') }
  } catch {
    return { problem: loadFailed(kind) }
  }
}

/** Load the image for a preview. Resolves to null when nobody waits for it any more. */
export async function loadPreview(source: PreviewSource): Promise<PreviewResult | null> {
  const { kind, key, imageFn, begin } = source
  let external: ExternalImage | null
  let serverDate: string | null
  try {
    const res = await imageFn(encodeKey(key))
    if (res.ok) return { blob: await res.blob(), from: 'server' }
    if (res.status !== 404) return { problem: loadFailed(kind) }
    external = await res.json().catch(() => null)
    // Rows can outlive their files.
    if (!external?.external_cache_only) return { problem: notStored(kind) }
    serverDate = res.headers.get('Date')
  } catch {
    return { problem: loadFailed(kind) }
  }

  if (!external.cdn_url) return renderPreview(source)
  if (!begin('cdn')) return null
  const copy = await loadFromCdn(external.cdn_url, external.created_at, serverDate)
  return typeof copy === 'object' ? { ...copy, from: 'cdn' } : renderPreview(source, copy === 'old')
}
