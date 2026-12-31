# @brxsys/ui-kit

The shared look for the system UI and every package UI. The design source is the Penpot export at `.drafts/ui.penpot` (the "UI library" page).

## Use it from a workspace project

The repo root is a pnpm workspace. Add the project to `pnpm-workspace.yaml`, then:

```sh
pnpm add '@brxsys/ui-kit@workspace:*'
```

```tsx
import '@brxsys/ui-kit/styles.css' // once, at the entry point
import { Button, Card, CardHeader } from '@brxsys/ui-kit'
import { Plus } from '@brxsys/ui-kit/icons' // lucide icons
```

The kit ships TypeScript and CSS sources, and needs no build step for this; the consuming app's Vite build compiles them. In Vite, set `resolve.dedupe: ['react', 'react-dom']` so the kit and the app share one React.

For Docker builds the project needs the repo root as its context. See `system/.docker/` for the dev (bind-mount) and release (multi-stage) setup.

## Use it without a bundler

```sh
pnpm --filter @brxsys/ui-kit build
```

This makes `dist/standalone.css` (`@brxsys/ui-kit/standalone.css`): the styles as one file with the fonts in it, which loads nothing, so it also works in a sandboxed frame without a network. Modals, toasts and Mermaid diagrams aren't in it, because they need the components' scripts. `data-theme="dark"` on `<html>` works here too.

A page writes the markup the components would. Radio buttons and a slider, for example:

```html
<label class="bx-check-row">
  <input type="radio" name="keep" class="bx-radio" checked />
  <span class="bx-check-row-text">
    <span class="bx-check-row-title">A week</span>
    <span class="bx-check-row-description">Enough to undo a bad update.</span>
  </span>
</label>

<label class="bx-slider-field">
  <span class="bx-slider-head">
    <span class="bx-check-row-title">Memory</span>
    <span class="bx-slider-value" aria-hidden="true">4 GB</span>
  </span>
  <span class="bx-check-row-description">The package restarts when it needs more.</span>
  <input type="range" class="bx-slider" min="1" max="16" value="4" />
</label>
```

The slider fills up to its thumb by itself; only the text in `bx-slider-value` needs a script. A disabled one also gets `bx-check-row--disabled` or `bx-slider-field--disabled` on its label.

## What's inside

- `src/styles/tokens.css`: colours, type, spacing, radius and shadows as `--bx-*` CSS variables. Dark mode is `data-theme="dark"` on `<html>`. `useTheme()` / `setTheme()` switch it and remember the choice.
- `src/styles/*.css`: plain `bx-*` classes. The React components are thin wrappers around them, so a page without React can use the classes directly.
- `src/components/`:
  - buttons: `Button`, `IconButton`, `LinkButton`;
  - status: `Pill`, `Chip`, `NavItem`, `Avatar`, `IconCircle`, `Brand`;
  - forms: `Field`, `Input`, `CopyField`, `Select`, `Toggle`, `Checkbox`, `Radio`, `Slider`;
  - layout: `Container`, `PageHeader`, `Card`, `Stat`, `Meter`;
  - lists: `List`, `DescriptionList`, `Table`, `Steps`;
  - feedback: `Modal`, `Banner`, `EmptyState`, `CodeBlock`, toasts via `ToastProvider` / `useToast`;
  - Back closes an open `Modal` instead of leaving the page: it has a history entry of its own while open (`backStack.ts`). Other overlays get the same with `useBackToClose(open, onClose)`, or `pushBackEntry` / `afterBackEntries` outside React (the shell's modals);
  - Markdown: `MermaidBlock` draws a ```` ```mermaid ```` block (with `mermaidSource` / `fenceClosed` to find one in react-markdown's `pre`), `Lightbox` shows content full size. Mermaid is loaded with `import()` on the first diagram, so it stays out of an app's main chunk.

## Phones and touch screens

One set of breakpoints for the kit and every package. CSS variables can't be used in `@media`, so write the values out:

| Name | Query | Meaning |
|---|---|---|
| phone | `@media (width < 640px)` | One column, 16px side padding, modals as bottom sheets. |
| tablet | `@media (width < 960px)` | Phones included: side panels collapse, two-column layouts stack. |
| touch | `@media (pointer: coarse)` | Hit areas of at least 40×40px (grow them with a `::before`, keep the drawn size). |
| hover | `@media (hover: hover)` | Wrap anything shown *only* on hover (row actions, chevrons) in this, and show it by default otherwise. |

- **No page zoom.** Every app's `index.html` sets `<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover, interactive-widget=resizes-content">`. Only the system's (the top-level page) counts in the browser; the packages keep the same so they behave alike when opened on their own. `interactive-widget=resizes-content` makes Android shrink the page for the on-screen keyboard, so a bottom sheet's buttons stay above it.
- The kit's base styles set `touch-action: pan-x pan-y` on `html` and `body`, so pinch and double-tap don't zoom inside package frames either. An element that zooms or pans itself (a VNC screen, a graph editor) sets `touch-action: none` and handles the gestures.
- Fields are 16px on phones and touch screens (iOS zooms in on a smaller focused field whatever the viewport says). Package inputs that set their own size need the same.
- Edge-to-edge parts pad with `env(safe-area-inset-*)` (`viewport-fit=cover` lets the page go under the notch): `Container`, the toasts and the modal sheet do.
- `Table` wraps the table in a `bx-table-wrap` that scrolls sideways when it doesn't fit; `wrapperClassName` styles that wrapper.
- Size things with `dvh`, not `vh`: `100vh` includes the browser's bars on phones.

Colour only carries status: blue means working, peach means it's your turn, green means healthy, and rose means it needs a look. Accent marks selection and identity.

## Gallery

```sh
pnpm --filter @brxsys/ui-kit dev
```

This serves `demo/`, a page showing every component in both themes. Check changes at 375px wide too: nothing may scroll sideways, and the modal opens as a bottom sheet.
