import { describe, it, expect } from 'vitest'
import { createPinia } from 'pinia'
import { mount } from '@vue/test-utils'
import LegalView from '@/views/LegalView.vue'

describe('LegalView', () => {
  const wrapper = mount(LegalView, {
    global: {
      plugins: [createPinia()],
      stubs: { 'router-link': { template: '<a :href="to"><slot /></a>', props: ['to'] } },
    },
  })

  it('shows every section of the terms', () => {
    expect(wrapper.find('h1').text()).toBe('Terms of Service')
    expect(wrapper.text()).toContain('Last updated: December 25, 2026')
    expect(wrapper.text()).toContain('This product uses the TMDB API but is not endorsed or certified by TMDB.')
    expect(wrapper.text()).toContain('OpenPosterDB uses Trakt but is not endorsed or certified by Trakt.')
    const headings = wrapper.findAll('main h2').map((h) => h.text())
    expect(headings.slice(0, 3)).toEqual(['Service Description', 'Disclaimer', 'Intellectual Property'])
  })

  it('links back home', () => {
    expect(wrapper.findAll('main a').find((a) => a.text() === 'Back')!.attributes('href')).toBe('/')
  })
})
