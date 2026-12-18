/** Pane identity is separate from geometry so that splitting never replaces a live terminal. */
export const MAX_TERMINAL_PANES = 6
export type SplitAxis = 'x' | 'y'
export type TerminalPane = { key: string; title: string; primary?: true; slot?: number }
export type TerminalSplit = { axis: SplitAxis; first: TerminalTree; second: TerminalTree; ratio: number }
export type TerminalTree = TerminalPane | TerminalSplit
export type PaneLayout = { root: TerminalTree; active: string; expanded: boolean }

export function firstPane(node: TerminalTree): TerminalPane {
  return 'axis' in node ? firstPane(node.first) : node
}

export function terminalPanes(node: TerminalTree): TerminalPane[] {
  return 'axis' in node ? [...terminalPanes(node.first), ...terminalPanes(node.second)] : [node]
}

function change(root: TerminalTree, target: TerminalTree, replace: TerminalTree | undefined): TerminalTree | undefined {
  if (root === target) return replace
  if (!('axis' in root)) return root
  const first = change(root.first, target, replace)
  const second = change(root.second, target, replace)
  if (!first || !second) return first ?? second
  return first === root.first && second === root.second ? root : { ...root, first, second }
}

export function addPane(layout: PaneLayout, target: string, axis: SplitAxis, key: string, title: string): PaneLayout {
  const panes = terminalPanes(layout.root)
  const first = panes.find(item => item.key === target)
  if (!first || !key || panes.length >= MAX_TERMINAL_PANES || panes.some(p => p.key === key)) return layout
  let slot = 1
  while (panes.some(p => p.slot === slot)) slot++
  const root = change(layout.root, first, { axis, first, second: { key, title, slot }, ratio: .5 })!
  return { root, active: key, expanded: false }
}

export function removePane(layout: PaneLayout, key: string): PaneLayout {
  const pane = terminalPanes(layout.root).find(p => p.key === key)
  if (!pane || pane.primary) return layout
  const root = change(layout.root, pane, undefined) ?? layout.root
  return { root, active: layout.active === key ? firstPane(root).key : layout.active, expanded: layout.active !== key && layout.expanded }
}

export function resizeSplit(root: TerminalTree, split: TerminalSplit, fraction: number): TerminalTree {
  if (!Number.isFinite(fraction)) return root
  return change(root, split, { ...split, ratio: Math.min(.85, Math.max(.15, fraction)) })!
}

/** Relative rectangles, with the gutter centered on the split. */
export interface PaneBox { x: number; y: number; w: number; h: number }
export function paneGeometry(root: TerminalTree) {
  const panes: { pane: TerminalPane; box: PaneBox }[] = []
  const dividers: { split: TerminalSplit; box: PaneBox; id: string }[] = []
  function visit(node: TerminalTree, box: PaneBox) {
    if (!('axis' in node)) { panes.push({ pane: node, box }); return }
    const { ratio, first, second } = node
    dividers.push({ split: node, box, id: firstPane(second).key })
    const { x, y, w, h } = box
    if (node.axis === 'x') {
      visit(first, { ...box, w: w * ratio })
      visit(second, { ...box, x: x + w * ratio, w: w * (1 - ratio) })
    } else {
      visit(first, { ...box, h: h * ratio })
      visit(second, { ...box, y: y + h * ratio, h: h * (1 - ratio) })
    }
  }
  visit(root, { x: 0, y: 0, w: 1, h: 1 })
  return { panes, dividers }
}
