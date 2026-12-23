import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises, type VueWrapper } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import LoginView from '@/views/LoginView.vue'

const mockRouter = {
  push: vi.fn(),
  replace: vi.fn(),
}

const mockAuthStore = {
  checkSetupRequired: vi.fn().mockResolvedValue(false),
  login: vi.fn(),
  loginWithApiKey: vi.fn(),
  loadFreeKeyDefaults: vi.fn().mockResolvedValue(undefined),
  isAuthenticated: false,
  freeApiKeyEnabled: false,
  disablePublicPages: false,
  freeKeyDefaults: null,
}

vi.mock('vue-router', () => ({
  useRouter: () => mockRouter,
}))

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => mockAuthStore,
}))

function mountView() {
  return mount(LoginView, {
    global: {
      plugins: [createPinia()],
      stubs: {
        Button: {
          template: '<button><slot /></button>',
          props: ['disabled'],
        },
        'router-link': {
          template: '<a><slot /></a>',
          props: ['to'],
        },
      },
    },
  })
}

function modeButton(wrapper: VueWrapper, name: string) {
  return wrapper.findAll('[role="radio"]').find((b) => b.text() === name)!
}
const chooseMode = (wrapper: VueWrapper, name: string) => modeButton(wrapper, name).trigger('click')

describe('LoginView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    mockAuthStore.checkSetupRequired.mockResolvedValue(false)
    mockAuthStore.login.mockReset()
    mockAuthStore.loginWithApiKey.mockReset()
    mockAuthStore.freeApiKeyEnabled = false
    mockAuthStore.disablePublicPages = false
  })

  it('renders admin login form by default', async () => {
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.find('input#username').exists()).toBe(true)
    expect(wrapper.find('input#password').exists()).toBe(true)
    expect(wrapper.find('button[type="submit"]').exists()).toBe(true)
  })

  it('shows error message on failed admin login', async () => {
    mockAuthStore.login.mockResolvedValue(false)
    const wrapper = mountView()
    await flushPromises()

    await wrapper.find('input#username').setValue('user')
    await wrapper.find('input#password').setValue('wrong')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(wrapper.text()).toContain('Invalid username or password')
  })

  it('calls auth.login on admin form submit', async () => {
    mockAuthStore.login.mockResolvedValue(true)
    const wrapper = mountView()
    await flushPromises()

    await wrapper.find('input#username').setValue('admin')
    await wrapper.find('input#password').setValue('secret')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(mockAuthStore.login).toHaveBeenCalledWith('admin', 'secret')
    expect(mockRouter.push).toHaveBeenCalledWith('/admin')
  })

  it('toggles to API key mode', async () => {
    const wrapper = mountView()
    await flushPromises()

    // Choose the other mode
    await chooseMode(wrapper, 'API key')
    await flushPromises()

    // Should show API key input, not username/password
    expect(wrapper.find('input#apikey').exists()).toBe(true)
    expect(wrapper.find('input#username').exists()).toBe(false)
    expect(wrapper.find('input#password').exists()).toBe(false)
    expect(modeButton(wrapper, 'API key').attributes('aria-checked')).toBe('true')
  })

  it('calls loginWithApiKey in apikey mode', async () => {
    mockAuthStore.loginWithApiKey.mockResolvedValue(true)
    const wrapper = mountView()
    await flushPromises()

    // Switch to API key mode
    await chooseMode(wrapper, 'API key')
    await flushPromises()

    await wrapper.find('input#apikey').setValue('my-secret-key')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(mockAuthStore.loginWithApiKey).toHaveBeenCalledWith('my-secret-key')
    expect(mockRouter.push).toHaveBeenCalledWith('/key-settings')
  })

  it('shows error on failed API key login', async () => {
    mockAuthStore.loginWithApiKey.mockResolvedValue(false)
    const wrapper = mountView()
    await flushPromises()

    await chooseMode(wrapper, 'API key')
    await flushPromises()

    await wrapper.find('input#apikey').setValue('bad-key')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(wrapper.text()).toContain('Invalid API key')
  })

  it('shows free API key card when freeApiKeyEnabled is true', async () => {
    mockAuthStore.freeApiKeyEnabled = true
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('Free API key')
    expect(wrapper.text()).toContain('t0-free-rpdb')
  })

  it('hides free API key card when freeApiKeyEnabled is false', async () => {
    mockAuthStore.freeApiKeyEnabled = false
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).not.toContain('Free API key')
    expect(wrapper.text()).not.toContain('t0-free-rpdb')
  })

  it('shows back to home link when disablePublicPages is false', async () => {
    mockAuthStore.disablePublicPages = false
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).toContain('Back to home')
  })

  it('hides back to home link when disablePublicPages is true', async () => {
    mockAuthStore.disablePublicPages = true
    const wrapper = mountView()
    await flushPromises()

    expect(wrapper.text()).not.toContain('Back to home')
  })

  it('toggles back to admin mode from apikey mode', async () => {
    const wrapper = mountView()
    await flushPromises()

    // Toggle to apikey
    await chooseMode(wrapper, 'API key')
    await flushPromises()
    expect(wrapper.find('input#apikey').exists()).toBe(true)

    // Toggle back to admin
    await chooseMode(wrapper, 'Admin')
    await flushPromises()
    expect(wrapper.find('input#username').exists()).toBe(true)
    expect(wrapper.find('input#apikey').exists()).toBe(false)
    expect(modeButton(wrapper, 'Admin').attributes('aria-checked')).toBe('true')
  })

  it('lets password managers fill the admin form, and keeps them off the API key', async () => {
    const wrapper = mountView()
    await flushPromises()
    expect(wrapper.find('#username').attributes('autocomplete')).toBe('username')
    expect(wrapper.find('#password').attributes('autocomplete')).toBe('current-password')
    await chooseMode(wrapper, 'API key')
    expect(wrapper.find('#apikey').attributes('autocomplete')).toBe('off')
  })

  it('announces a failed login, marks the fields and focuses the password', async () => {
    mockAuthStore.login.mockResolvedValue(false)
    const wrapper = mountView()
    await flushPromises()
    document.body.appendChild(wrapper.element)

    await wrapper.find('#password').setValue('wrong')
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(wrapper.find('[role="alert"]').text()).toBe('Invalid username or password')
    expect(wrapper.find('#password').attributes('aria-invalid')).toBe('true')
    expect(document.activeElement?.id).toBe('password')
    document.body.innerHTML = ''
  })

  it.each(['Admin', 'API key'])('shows any other problem as it is, without blaming the fields (%s)', async (mode) => {
    const problem = () => Promise.reject(new Error('The server has a problem.'))
    mockAuthStore.login.mockImplementation(problem)
    mockAuthStore.loginWithApiKey.mockImplementation(problem)
    const wrapper = mountView()
    await flushPromises()
    await chooseMode(wrapper, mode)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toBe('The server has a problem.')
    expect(wrapper.find('[aria-invalid]').exists()).toBe(false)
  })

  it('clears the error when the mode changes', async () => {
    mockAuthStore.login.mockResolvedValue(false)
    const wrapper = mountView()
    await flushPromises()
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    await chooseMode(wrapper, 'API key')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').exists()).toBe(false)
  })
})
