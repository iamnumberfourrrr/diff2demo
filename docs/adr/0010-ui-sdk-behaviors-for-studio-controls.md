# Studio controls take their behavior from UI SDK; the look stays Storyboard

The Studio's interactive controls (tabs, menus, selects, collapsible panes, the Pick action menu, the Step accordion) get focus, keyboard, dismissal, popup and ARIA behavior from UI SDK (`@ui-sdk/core` + `@ui-sdk/react`, vercel-labs/ui) instead of being hand-rolled. UI SDK ships behaviors only, so every control keeps the Storyboard look from `packages/studio/DESIGN.md` and `base.css` tokens; no second visual language enters the Studio. It is adopted as controls are built or touched (starting with M2.2: Live Page), not in one sweep.

## Considered Options

- Keep hand-rolled controls: no dependency, but the M2.2 surfaces (Pick menu on a streamed page, accordion, collapsible pane) need exactly the focus and dismissal logic that is easiest to get wrong.
- Radix UI / React Aria: mature, but Radix brings its own styling assumptions, and both are React-only APIs that agents use less consistently than UI SDK's documented primitives and skill.

## Consequences

- UI SDK is in beta (React 19+): pin exact versions and expect breaking changes on upgrade.
- Until the migration finishes, untouched screens (Projects, ConfigEditor) keep hand-rolled controls.
