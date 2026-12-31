import { build } from 'vite'
import { beforeAll, describe, expect, it } from 'vitest'

describe('the standalone CSS file', () => {
  let files: { fileName: string; source?: unknown }[] = []
  let css = ''

  beforeAll(async () => {
    const root = decodeURIComponent(new URL('..', import.meta.url).pathname)
    const result = await build({
      root,
      configFile: `${root}vite.standalone.config.ts`,
      logLevel: 'silent',
      build: { write: false },
    })
    files = (result as { output: typeof files }).output
    css = String(files.find((file) => file.fileName === 'standalone.css')?.source)
  }, 30_000)

  it('is a single file that loads nothing', () => {
    expect(files.filter((file) => file.fileName.endsWith('.css') || file.fileName.includes('woff'))).toHaveLength(1)
    expect(css).not.toContain('@import')
    const urls = [...css.matchAll(/url\(["']?([^)]{0,30})/g)].map((match) => match[1])
    expect(urls.length).toBeGreaterThan(0)
    expect(urls.filter((url) => !url.startsWith('data:font/woff2;base64,'))).toEqual([])
  })

  it('has the fonts, both themes and the controls', () => {
    for (const part of ['DM Sans Variable', 'JetBrains Mono Variable', 'data-theme=', '.bx-radio', '.bx-slider']) {
      expect(css).toContain(part)
    }
  })

  it('keeps the styles of both browser engines for the slider', () => {
    expect(css).toContain('::-webkit-slider-thumb')
    expect(css).toContain('::-moz-range-thumb')
  })

  it('leaves out what needs a component', () => {
    expect(css).not.toMatch(/\.bx-(modal|toast|mermaid|lightbox)/)
  })
})
