import { describe, it, expect, vi, beforeEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useAuthStore } from '@/stores/auth'

const localStorageMock: Record<string, string> = {}
const localStorageStub = {
  getItem: vi.fn((key: string) => localStorageMock[key] ?? null),
  setItem: vi.fn((key: string, value: string) => {
    localStorageMock[key] = value
  }),
  removeItem: vi.fn((key: string) => {
    delete localStorageMock[key]
  }),
}

const sessionStorageMock: Record<string, string> = {}
const sessionStorageStub = {
  getItem: vi.fn((key: string) => sessionStorageMock[key] ?? null),
  setItem: vi.fn((key: string, value: string) => {
    sessionStorageMock[key] = value
  }),
  removeItem: vi.fn((key: string) => {
    delete sessionStorageMock[key]
  }),
}

vi.stubGlobal('localStorage', localStorageStub)
vi.stubGlobal('sessionStorage', sessionStorageStub)

function mockFetchSuccess(data: Record<string, unknown>, ok = true) {
  return vi.fn().mockResolvedValue({
    ok,
    status: ok ? 200 : 401,
    json: () => Promise.resolve(data),
  })
}

describe('auth store', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    Object.keys(localStorageMock).forEach((k) => delete localStorageMock[k])
    Object.keys(sessionStorageMock).forEach((k) => delete sessionStorageMock[k])
    vi.restoreAllMocks()
    vi.stubGlobal('localStorage', localStorageStub)
    vi.stubGlobal('sessionStorage', sessionStorageStub)
  })

  it('token is set via login and stored in localStorage', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'abc123' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    expect(auth.token).toBe('abc123')
    expect(localStorageStub.setItem).toHaveBeenCalledWith('token', 'abc123')
  })

  it('logout clears token from localStorage and sets null', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'abc123' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    auth.logout()
    expect(auth.token).toBeNull()
    expect(localStorageStub.removeItem).toHaveBeenCalledWith('token')
  })

  it('isAuthenticated is true when token set', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'abc123' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    expect(auth.isAuthenticated).toBe(true)
  })

  it('isAuthenticated is false when token is null', () => {
    const auth = useAuthStore()
    expect(auth.isAuthenticated).toBe(false)
  })

  it('login returns true on success', async () => {
    const fetchMock = mockFetchSuccess({ token: 'new-token' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.login('user', 'pass')

    expect(result).toBe(true)
    expect(auth.token).toBe('new-token')
    expect(fetchMock).toHaveBeenCalledWith(
      expect.stringContaining('/api/auth/login'),
      expect.objectContaining({ method: 'POST' }),
    )
  })

  it('login returns false on failure', async () => {
    const fetchMock = mockFetchSuccess({}, false)
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.login('user', 'wrong')

    expect(result).toBe(false)
    expect(auth.token).toBeNull()
  })

  it('setup sets token and setupRequired=false', async () => {
    const fetchMock = mockFetchSuccess({ token: 'setup-token' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.setup('admin', 'password123')

    expect(result).toBe(true)
    expect(auth.token).toBe('setup-token')
    expect(auth.setupRequired).toBe(false)
  })

  it('refresh updates token', async () => {
    localStorageMock['token'] = 'old-token'
    const fetchMock = mockFetchSuccess({ token: 'refreshed-token' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.refresh()

    expect(result).toBe(true)
    expect(auth.token).toBe('refreshed-token')
  })

  it('logout clears token and sets setupRequired to null', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'abc' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    auth.logout()
    expect(auth.token).toBeNull()
    expect(auth.setupRequired).toBeNull()
  })

  it('loads the free key defaults again after logout', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ lang: 'en' }))
    const auth = useAuthStore()
    await auth.loadFreeKeyDefaults()
    auth.logout()
    expect(auth.freeKeyDefaults).toBeNull()

    vi.stubGlobal('fetch', mockFetchSuccess({ lang: 'de' }))
    await auth.loadFreeKeyDefaults()
    expect(auth.freeKeyDefaults).toEqual({ lang: 'de' })
  })

  it('ignores free key defaults requested before logout', async () => {
    const answers: ((lang: string) => void)[] = []
    vi.stubGlobal('fetch', vi.fn(() => new Promise((resolve) => {
      answers.push((lang) => resolve(new Response(JSON.stringify({ lang }))))
    })))
    const auth = useAuthStore()
    const before = auth.loadFreeKeyDefaults()
    auth.logout()
    const after = auth.loadFreeKeyDefaults()
    expect(answers).toHaveLength(2)

    answers[0]!('en')
    await before
    expect(auth.freeKeyDefaults).toBeNull()
    // The newer request is still the shared one.
    void auth.loadFreeKeyDefaults()
    expect(answers).toHaveLength(2)

    answers[1]!('de')
    await after
    expect(auth.freeKeyDefaults).toEqual({ lang: 'de' })
  })

  it('checkSetupRequired caches result on second call', async () => {
    const fetchMock = mockFetchSuccess({ setup_required: true })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const first = await auth.checkSetupRequired()
    const second = await auth.checkSetupRequired()

    expect(first).toBe(true)
    expect(second).toBe(true)
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })

  it('refresh returns false on failure', async () => {
    localStorageMock['token'] = 'old-token'
    const fetchMock = mockFetchSuccess({}, false)
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.refresh()

    expect(result).toBe(false)
    expect(auth.token).toBe('old-token')
  })

  it('setup returns false on failure', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: false, status: 403 })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    const result = await auth.setup('admin', 'password123')

    expect(result).toBe(false)
    expect(auth.token).toBeNull()
  })

  describe.each([
    ['login', (auth: ReturnType<typeof useAuthStore>) => auth.login('user', 'pass')],
    ['API key login', (auth: ReturnType<typeof useAuthStore>) => auth.loginWithApiKey('key')],
    ['setup', (auth: ReturnType<typeof useAuthStore>) => auth.setup('user', 'password123')],
  ])('%s says what went wrong', (_, signIn) => {
    it.each([
      ['a wrong value', () => new Response('{"error":"Invalid username"}', { status: 400 }), 'Invalid username'],
      ['too many attempts', () => new Response('Too many requests.', { status: 429, headers: { 'Retry-After': '42' } }), 'Too many attempts. Try again in 42 seconds.'],
      ['too many attempts, without a time', () => new Response('', { status: 429 }), 'Too many attempts. Try again in a moment.'],
      ['a server error', () => new Response('{"error":"Internal server error"}', { status: 500 }), 'The server has a problem. Try again later.'],
      ['a page of a proxy', () => new Response('<html>', { status: 502 }), 'The server has a problem. Try again later.'],
      ['a page in place of the answer', () => new Response('<html>'), 'The server has a problem. Try again later.'],
      ['no connection', () => Promise.reject(new TypeError('Failed to fetch')), 'Could not reach the server. Check your connection and try again.'],
    ])('for %s', async (_, respond, message) => {
      vi.stubGlobal('fetch', vi.fn(async () => respond()))
      const auth = useAuthStore()
      await expect(signIn(auth)).rejects.toThrow(message)
      expect(auth.isAuthenticated).toBe(false)
    })
  })

  it('ignores spaces around a pasted API key', async () => {
    const fetchMock = mockFetchSuccess({ token: 't', name: 'n', key_prefix: 'p' })
    vi.stubGlobal('fetch', fetchMock)
    await useAuthStore().loginWithApiKey(' key\n')
    expect(JSON.parse(fetchMock.mock.calls[0]![1].body)).toEqual({ api_key: 'key' })
  })

  it('checkSetupRequired throws on network error', async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 500,
      json: () => Promise.resolve({}),
    })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await expect(auth.checkSetupRequired()).rejects.toThrow('status check failed')
  })

  it('login sends credentials include', async () => {
    const fetchMock = mockFetchSuccess({ token: 'tok' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.login('user', 'pass')

    const [, options] = fetchMock.mock.calls[0]!
    expect(options.credentials).toBe('include')
  })

  it('setup sends credentials include', async () => {
    const fetchMock = mockFetchSuccess({ token: 'tok' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.setup('user', 'password123')

    const [, options] = fetchMock.mock.calls[0]!
    expect(options.credentials).toBe('include')
  })

  it('refresh sends credentials include', async () => {
    localStorageMock['token'] = 'old-token'
    const fetchMock = mockFetchSuccess({ token: 'tok' })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.refresh()

    const [, options] = fetchMock.mock.calls[0]!
    expect(options.credentials).toBe('include')
  })

  it('setup failure does not change setupRequired', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: false, status: 403 })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.setup('admin', 'password123')

    // setupRequired should still be null (not changed on failure)
    expect(auth.setupRequired).toBeNull()
  })

  it('initializes token from localStorage', () => {
    localStorageMock['token'] = 'persisted-token'
    const auth = useAuthStore()
    expect(auth.token).toBe('persisted-token')
  })

  it('isAdminSession is true only with admin token', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'abc123' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    expect(auth.isAdminSession).toBe(true)
    expect(auth.isApiKeySession).toBe(false)
  })

  it('isApiKeySession is true only with API key token', async () => {
    vi.stubGlobal(
      'fetch',
      mockFetchSuccess({ token: 'jwt-token', name: 'test-key', key_prefix: 'abc' }),
    )
    const auth = useAuthStore()
    await auth.loginWithApiKey('raw-key')
    expect(auth.isApiKeySession).toBe(true)
    expect(auth.isAdminSession).toBe(false)
  })

  it('loginWithApiKey stores JWT token in sessionStorage', async () => {
    vi.stubGlobal(
      'fetch',
      mockFetchSuccess({ token: 'jwt-token', name: 'my-key', key_prefix: 'xyz' }),
    )
    const auth = useAuthStore()
    const ok = await auth.loginWithApiKey('raw-key')
    expect(ok).toBe(true)
    expect(auth.apiKeyToken).toBe('jwt-token')
    expect(sessionStorageStub.setItem).toHaveBeenCalledWith('apiKeyToken', 'jwt-token')
    expect(auth.apiKeyInfo).toEqual({ name: 'my-key', key_prefix: 'xyz' })
  })

  it('loginWithApiKey returns false on failure', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({}, false))
    const auth = useAuthStore()
    const ok = await auth.loginWithApiKey('bad-key')
    expect(ok).toBe(false)
    expect(auth.apiKeyToken).toBeNull()
  })

  it('logoutApiKey clears API key session', async () => {
    vi.stubGlobal(
      'fetch',
      mockFetchSuccess({ token: 'jwt-token', name: 'k', key_prefix: 'x' }),
    )
    const auth = useAuthStore()
    await auth.loginWithApiKey('key')
    auth.logoutApiKey()
    expect(auth.apiKeyToken).toBeNull()
    expect(auth.apiKeyInfo).toBeNull()
    expect(auth.isApiKeySession).toBe(false)
    expect(sessionStorageStub.removeItem).toHaveBeenCalledWith('apiKeyToken')
  })

  it('isAuthenticated is true for either session type', async () => {
    vi.stubGlobal(
      'fetch',
      mockFetchSuccess({ token: 'jwt', name: 'k', key_prefix: 'x' }),
    )
    const auth = useAuthStore()
    expect(auth.isAuthenticated).toBe(false)
    await auth.loginWithApiKey('key')
    expect(auth.isAuthenticated).toBe(true)
  })

  it('logout clears both admin and API key sessions', async () => {
    vi.stubGlobal('fetch', mockFetchSuccess({ token: 'tok' }))
    const auth = useAuthStore()
    await auth.login('user', 'pass')
    auth.logout()
    expect(auth.isAdminSession).toBe(false)
    expect(auth.isApiKeySession).toBe(false)
    expect(auth.isAuthenticated).toBe(false)
  })

  it('initializes apiKeyToken from sessionStorage', () => {
    sessionStorageMock['apiKeyToken'] = 'persisted-jwt'
    const auth = useAuthStore()
    expect(auth.apiKeyToken).toBe('persisted-jwt')
    expect(auth.isApiKeySession).toBe(true)
  })

  it('freeApiKeyEnabled defaults to false', () => {
    const auth = useAuthStore()
    expect(auth.freeApiKeyEnabled).toBe(false)
  })

  it('checkSetupRequired populates freeApiKeyEnabled from response', async () => {
    const fetchMock = mockFetchSuccess({ setup_required: false, free_api_key_enabled: true })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.checkSetupRequired()

    expect(auth.freeApiKeyEnabled).toBe(true)
  })

  it('checkSetupRequired sets freeApiKeyEnabled false when not in response', async () => {
    const fetchMock = mockFetchSuccess({ setup_required: false })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.checkSetupRequired()

    expect(auth.freeApiKeyEnabled).toBe(false)
  })

  it('disablePublicPages defaults to false', () => {
    const auth = useAuthStore()
    expect(auth.disablePublicPages).toBe(false)
  })

  it('checkSetupRequired populates disablePublicPages from response', async () => {
    const fetchMock = mockFetchSuccess({ setup_required: false, disable_public_pages: true })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.checkSetupRequired()

    expect(auth.disablePublicPages).toBe(true)
  })

  it('checkSetupRequired sets disablePublicPages false when not in response', async () => {
    const fetchMock = mockFetchSuccess({ setup_required: false })
    vi.stubGlobal('fetch', fetchMock)
    const auth = useAuthStore()

    await auth.checkSetupRequired()

    expect(auth.disablePublicPages).toBe(false)
  })
})
