import { FREE_API_KEY } from '@/lib/constants'

/** Address other programs reach this server at, without a trailing slash. */
export function serverUrl(): string {
  return new URL(import.meta.env.VITE_API_URL || '/', window.location.origin).href.replace(/\/$/, '')
}

/** The key to show in URLs: the free one where it works, else the docs' placeholder. */
export function apiKeyText(freeKeyEnabled: boolean): string {
  return freeKeyEnabled ? FREE_API_KEY : '{api_key}'
}

export const REPO_URL = 'https://github.com/PNRxA/openposterdb'
export const DOCS_URL = `${REPO_URL}/blob/main/docs`
