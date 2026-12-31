/**
 * Why `value`, which is JSON, doesn't fit `schema`, for the user, or null when it does. It knows the part
 * of JSON Schema that `output.rs` lets through: keep them alike.
 *
 * It runs in the page and, as text, in the sandboxed frame (see `document.ts`), so it can't import anything.
 */
export function misfit(schema, value, name = 'The answer') {
  const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value)
  const kinds = {
    string: ['a text', (value) => typeof value === 'string'],
    number: ['a number', (value) => typeof value === 'number'],
    integer: ['a whole number', Number.isInteger],
    boolean: ['yes or no', (value) => typeof value === 'boolean'],
    array: ['a list', Array.isArray],
    object: ['an object', isObject],
    null: ['empty', (value) => value === null],
  }
  // The same for equal values, in whatever order an object has its keys.
  const text = (value) => {
    if (Array.isArray(value)) return `[${value.map(text)}]`
    if (!isObject(value)) return JSON.stringify(value)
    return `{${Object.keys(value)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${text(value[key])}`)}}`
  }
  const items = (count) => `${count} ${count === 1 ? 'item' : 'items'}`
  const letters = (count) => `${count} ${count === 1 ? 'character' : 'characters'}`

  const types = [schema.type].flat()
  if (!types.some((type) => kinds[type][1](value))) {
    return value === null ? `${name} is missing` : `${name} must be ${types.map((type) => kinds[type][0]).join(' or ')}`
  }
  if (schema.enum && !schema.enum.some((choice) => text(choice) === text(value))) {
    return `${name} must be one of: ${schema.enum.join(', ')}`
  }
  if (typeof value === 'number') {
    if (value < schema.minimum) return `${name} must be at least ${schema.minimum}`
    if (value > schema.maximum) return `${name} must be at most ${schema.maximum}`
  }
  if (typeof value === 'string') {
    const { length } = [...value]
    if (length < schema.minLength) {
      return length === 0 ? `${name} is empty` : `${name} needs at least ${letters(schema.minLength)}`
    }
    if (length > schema.maxLength) return `${name} can have at most ${letters(schema.maxLength)}, and has ${length}`
  }
  if (Array.isArray(value)) {
    if (value.length < schema.minItems) return `${name} needs at least ${items(schema.minItems)}`
    if (value.length > schema.maxItems) return `${name} can have at most ${items(schema.maxItems)}`
    if (schema.uniqueItems && new Set(value.map(text)).size < value.length) return `${name} has something twice`
    for (const [at, item] of value.entries()) {
      const wrong = schema.items && misfit(schema.items, item, `${name}, item ${at + 1},`)
      if (wrong) return wrong
    }
  }
  if (isObject(value)) {
    const { properties = {}, required = [], additionalProperties: others = true } = schema
    const called = (key) => `“${(Object.hasOwn(properties, key) && properties[key].title) || key.replaceAll('_', ' ')}”`
    const missing = required.find((key) => !Object.hasOwn(value, key))
    if (missing !== undefined) return `${called(missing)} is missing`
    for (const [key, field] of Object.entries(value)) {
      const rules = Object.hasOwn(properties, key) ? properties[key] : others
      if (rules === false) return `${called(key)} isn’t part of the answer`
      const wrong = rules === true ? null : misfit(rules, field, called(key))
      if (wrong) return wrong
    }
  }
  return null
}
