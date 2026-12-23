import { defineStore } from 'pinia'
import { ref, computed } from 'vue'
import { readError } from '@/components/images/operations'
import { authApi, type FreeKeyDefaults } from '@/lib/auth-api'

const SERVER_PROBLEM = 'The server has a problem. Try again later.'

/**
 * The body of a sign-in or setup answer, or null when it has the status `refused`.
 * Anything else that went wrong is thrown, with a message to show.
 */
async function answer(request: Promise<Response>, refused: number) {
  const res = await request.catch(() => {
    throw new Error('Could not reach the server. Check your connection and try again.')
  })
  if (res.status === refused) return null
  if (res.status === 429) {
    const seconds = Number(res.headers.get('Retry-After'))
    throw new Error(`Too many attempts. Try again in ${seconds > 1 ? `${seconds} seconds` : 'a moment'}.`)
  }
  if (res.status >= 500) throw new Error(SERVER_PROBLEM)
  if (!res.ok) throw new Error(await readError(res))
  return res.json().catch(() => {
    throw new Error(SERVER_PROBLEM)
  })
}

export const useAuthStore = defineStore('auth', () => {
  const token = ref<string | null>(localStorage.getItem('token'))
  const setupRequired = ref<boolean | null>(null)
  const freeApiKeyEnabled = ref(false)
  const disablePublicPages = ref(false)

  // Global default render settings the free key serves with. Fetched lazily and
  // memoized so the card (rendered on both the landing and login pages) reads it
  // once per session; the backend serves it from cache, so no repeat DB reads.
  // Logging out drops it: the settings may have been changed while signed in.
  const freeKeyDefaults = ref<FreeKeyDefaults | null>(null)
  let freeKeyDefaultsPromise: Promise<void> | null = null
  let logouts = 0

  async function loadFreeKeyDefaults(): Promise<void> {
    if (freeKeyDefaults.value) return
    if (freeKeyDefaultsPromise) return freeKeyDefaultsPromise
    const before = logouts
    freeKeyDefaultsPromise = (async () => {
      try {
        const res = await authApi.freeKeySettings()
        if (res.ok) {
          const defaults = await res.json()
          if (logouts === before) freeKeyDefaults.value = defaults
        }
      } catch {
        // Non-fatal: the card falls back to its built-in defaults.
      } finally {
        if (logouts === before) freeKeyDefaultsPromise = null
      }
    })()
    return freeKeyDefaultsPromise
  }

  // API key session state (sessionStorage so it clears on tab close)
  const apiKeyToken = ref<string | null>(sessionStorage.getItem('apiKeyToken'))
  const apiKeyInfo = ref<{ name: string; key_prefix: string } | null>(null)

  const isAdminSession = computed(() => !!token.value)
  const isApiKeySession = computed(() => !!apiKeyToken.value)
  const isAuthenticated = computed(() => isAdminSession.value || isApiKeySession.value)

  function setToken(t: string) {
    token.value = t
    localStorage.setItem('token', t)
  }

  function clearToken() {
    token.value = null
    localStorage.removeItem('token')
  }

  async function checkSetupRequired(): Promise<boolean> {
    if (setupRequired.value !== null) return setupRequired.value
    const res = await authApi.status()
    if (!res.ok) throw new Error(`status check failed: ${res.status}`)
    const data = await res.json()
    setupRequired.value = data.setup_required
    freeApiKeyEnabled.value = !!data.free_api_key_enabled
    disablePublicPages.value = !!data.disable_public_pages
    return data.setup_required
  }

  /** False when there already is an admin account. Throws for any other problem. */
  async function setup(username: string, password: string): Promise<boolean> {
    const data = await answer(authApi.setup(username, password), 403)
    if (!data) return false
    setToken(data.token)
    setupRequired.value = false
    return true
  }

  /** False when the credentials are wrong. Throws for any other problem. */
  async function login(username: string, password: string): Promise<boolean> {
    const data = await answer(authApi.login(username, password), 401)
    if (!data) return false
    setToken(data.token)
    return true
  }

  /** False when the key is wrong. Throws for any other problem. */
  async function loginWithApiKey(key: string): Promise<boolean> {
    const data = await answer(authApi.keyLogin(key.trim()), 401)
    if (!data) return false
    apiKeyToken.value = data.token
    sessionStorage.setItem('apiKeyToken', data.token)
    apiKeyInfo.value = { name: data.name, key_prefix: data.key_prefix }
    return true
  }

  function logoutApiKey() {
    apiKeyToken.value = null
    apiKeyInfo.value = null
    sessionStorage.removeItem('apiKeyToken')
  }

  // Refresh tokens work once, so requests that need a new access token at the
  // same time must share a single refresh.
  let refreshing: Promise<boolean> | null = null

  /** False when refused. Rejects when the server gave no proper answer, which is no reason to sign out. */
  function refresh(): Promise<boolean> {
    refreshing ??= refreshAcrossTabs().finally(() => {
      refreshing = null
    })
    return refreshing
  }

  /** Tabs share the refresh token too, so only one of them may spend it. */
  async function refreshAcrossTabs(): Promise<boolean> {
    const before = localStorage.getItem('token')
    // Another tab signed out.
    if (!before) return false
    // Missing on plain HTTP, where tabs then refresh independently.
    if (!navigator.locks) return requestToken()
    return navigator.locks.request('openposterdb-refresh', async () => {
      const latest = localStorage.getItem('token')
      if (latest === before) return requestToken()
      // Another tab refreshed, or signed out, while this one waited.
      if (latest) token.value = latest
      return !!latest
    })
  }

  async function requestToken(): Promise<boolean> {
    const before = token.value
    const res = await authApi.refresh()
    if (res.status === 401) return false
    if (!res.ok) throw new Error(`Your session could not be renewed (Error ${res.status}). Try again.`)
    const data = await res.json()
    // Signed out in the meantime: stay that way.
    if (token.value !== before) return token.value !== null
    setToken(data.token)
    return true
  }

  function logout() {
    clearToken()
    logoutApiKey()
    setupRequired.value = null
    logouts++
    freeKeyDefaults.value = null
    freeKeyDefaultsPromise = null
  }

  return {
    token,
    apiKeyToken,
    apiKeyInfo,
    isAuthenticated,
    isAdminSession,
    isApiKeySession,
    setupRequired,
    freeApiKeyEnabled,
    disablePublicPages,
    freeKeyDefaults,
    loadFreeKeyDefaults,
    checkSetupRequired,
    setup,
    login,
    loginWithApiKey,
    logoutApiKey,
    refresh,
    logout,
  }
})
