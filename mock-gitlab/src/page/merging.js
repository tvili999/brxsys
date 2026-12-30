import { h } from './dom.js'

const PIPELINES = { success: 'Let it pass', failed: 'Let it fail', running: 'Let it run' }

const MADE_STATUSES = ['checking', 'not_approved', 'requested_changes', 'blocked_status', 'something_new']

function pipelineRow({ pipeline }, change) {
  const others = Object.entries(PIPELINES).filter(([status]) => status !== pipeline)
  return h(
    'div',
    { class: 'row' },
    h('span', {}, 'Pipeline: ', h('strong', {}, pipeline ?? 'none')),
    ...others.map(([status, label]) =>
      h('button', { type: 'button', onclick: () => change({ pipeline: status }) }, label),
    ),
  )
}

function conflictsButton({ conflicts, made_to_conflict: made }, change) {
  if (conflicts && !made) return h('span', { class: 'muted' }, 'It really has conflicts')
  const label = made ? 'Take its conflicts back' : 'Give it conflicts'
  return h('button', { type: 'button', onclick: () => change({ conflicts: !made }) }, label)
}

function statusSelect({ made_merge_status: made }, change) {
  const statuses = [...new Set([...MADE_STATUSES, made])].filter(Boolean)
  const select = h(
    'select',
    { onchange: () => change({ detailed_merge_status: select.value || null }) },
    h('option', { value: '' }, 'As it is'),
    ...statuses.map((value) => h('option', { value, selected: value === made }, value)),
  )
  return h('label', { class: 'row' }, 'Say instead:', select)
}

export function merging(data, change) {
  const isOpen = data.state === 'opened'
  return [
    h(
      'div',
      { class: 'row' },
      h('span', {}, 'Merging: ', h('strong', {}, data.merge_status)),
      isOpen && conflictsButton(data, change),
      isOpen && statusSelect(data, change),
      data.rebasing && h('span', { class: 'tag' }, 'being rebased'),
      data.merge_error && h('span', { class: 'bad' }, data.merge_error),
    ),
    pipelineRow(data, change),
  ]
}
