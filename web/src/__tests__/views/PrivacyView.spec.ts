import { describe, it, expect } from 'vitest'
import { createPinia } from 'pinia'
import { mount } from '@vue/test-utils'
import PrivacyView from '@/views/PrivacyView.vue'

describe('PrivacyView', () => {
  const wrapper = mount(PrivacyView, {
    global: {
      plugins: [createPinia()],
      stubs: { 'router-link': { template: '<a :href="to"><slot /></a>', props: ['to'] } },
    },
  })

  it('shows every section of the policy', () => {
    expect(wrapper.find('h1').text()).toBe('Privacy Policy')
    expect(wrapper.text()).toContain('Last updated: December 25, 2026')
    expect(wrapper.findAll('main h2').map((h) => h.text())).toEqual([
      'Scope',
      'IP Addresses',
      'API Keys',
      'Usage Counts',
      'Administrator Accounts',
      'Hosted Plex Provider',
      'Cookies and Browser Storage',
      'Website Analytics',
      'Server Logs',
      'Third Parties',
      'How Long Data Is Kept',
      'Contact and Deletion',
      'Changes to This Policy',
    ])
  })

  it('says that self-hosted instances are not covered', () => {
    expect(wrapper.text()).toContain('whoever runs it is responsible for its data practices')
  })

  it('links to the public issue tracker with a warning', () => {
    const link = wrapper.findAll('main a').find((a) => a.text() === 'open an issue on GitHub')!
    expect(link.attributes('href')).toBe('https://github.com/PNRxA/openposterdb/issues')
    expect(wrapper.text()).toContain('Issues are public, so do not include API keys or private details.')
  })

  it('links back home', () => {
    expect(wrapper.findAll('main a').find((a) => a.text() === 'Back')!.attributes('href')).toBe('/')
  })
})
