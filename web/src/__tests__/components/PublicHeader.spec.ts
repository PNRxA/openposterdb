import { describe, it, expect, beforeEach } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import PublicHeader from '@/components/PublicHeader.vue'
import { useAuthStore } from '@/stores/auth'

function mountHeader(options = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:path(.*)*', component: { template: '<i />' } }],
  })
  return mount(PublicHeader, { global: { plugins: [router] }, ...options })
}

describe('PublicHeader', () => {
  beforeEach(() => {
    localStorage.clear()
    sessionStorage.clear()
    setActivePinia(createPinia())
  })

  it('links home, docs, GitHub and sign in', () => {
    const links = mountHeader().findAll('a').map((a) => [a.text(), a.attributes('href')])
    expect(links).toEqual([
      ['OpenPosterDB', '/'],
      ['API docs', '/docs'],
      ['GitHub', 'https://github.com/PNRxA/openposterdb'],
      ['Sign in', '/login'],
    ])
  })

  it('takes another primary action', () => {
    const w = mountHeader({ props: { primaryLabel: 'Go home', primaryTo: '/' } })
    expect(w.findAll('a').map((a) => a.text()).pop()).toBe('Go home')
  })

  it('hides public links from signed-out visitors when public pages are disabled', () => {
    useAuthStore().disablePublicPages = true
    const w = mountHeader()
    expect(w.text()).toContain('OpenPosterDB')
    expect(w.find('a[href="/"]').exists()).toBe(false)
    expect(w.find('a[href="/docs"]').exists()).toBe(false)
  })

  it('keeps them for a signed-in user', () => {
    localStorage.setItem('token', 'x')
    useAuthStore().disablePublicPages = true
    expect(mountHeader().find('a[href="/docs"]').exists()).toBe(true)
  })

  it('makes the brand the heading when given a tagline', () => {
    const w = mountHeader({ props: { tagline: 'Posters with ratings', links: [{ label: 'Self-host', href: '#host' }] } })
    expect(w.get('h1').text()).toBe('OpenPosterDB')
    expect(w.text()).toContain('Posters with ratings')
    expect(w.find('a[href="#host"]').exists()).toBe(true)
    expect(w.find('button[aria-label="Menu"]').exists()).toBe(true)
  })

  it('lets a page replace the links', () => {
    const w = mountHeader({ slots: { nav: '<button>Sign out</button>' } })
    expect(w.find('nav').exists()).toBe(false)
    expect(w.get('button').text()).toBe('Sign out')
  })
})
