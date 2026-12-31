import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { Radio, Slider } from './Forms'

describe('Radio', () => {
  it('is a bare radio button without texts', () => {
    expect(renderToStaticMarkup(<Radio name="keep" className="own" />)).toBe(
      '<input type="radio" class="bx-radio own" name="keep"/>',
    )
  })

  it('has its label and description in the row, and shows there that it is disabled', () => {
    const html = renderToStaticMarkup(<Radio name="keep" label="A week" description="Short" disabled />)
    expect(html).toMatch(/^<label class="bx-check-row bx-check-row--disabled"><input type="radio"[^>]* disabled=""/)
    expect(html).toContain('<span class="bx-check-row-title">A week</span>')
    expect(html).toContain('<span class="bx-check-row-description">Short</span>')
  })
})

describe('Slider', () => {
  it('is a bare range input without texts', () => {
    expect(renderToStaticMarkup(<Slider aria-label="Size" className="own" />)).toBe(
      '<input type="range" class="bx-slider own" aria-label="Size"/>',
    )
  })

  it('shows the formatted value, and reads it out as the value instead of as a part of the name', () => {
    const html = renderToStaticMarkup(
      <Slider label="Memory" showValue formatValue={(value) => `${value} GB`} defaultValue={4} />,
    )
    expect(html).toContain('<span class="bx-slider-value" aria-hidden="true">4 GB</span>')
    expect(html).toContain('aria-valuetext="4 GB"')
  })

  it('is no label of its own with only a value, so it can go into a Field', () => {
    expect(renderToStaticMarkup(<Slider showValue defaultValue={4} />)).toMatch(/^<span class="bx-slider-field">/)
  })
})
