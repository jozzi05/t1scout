# UI development

## Component catalog first

The UI is built from a small catalog of reusable components. The catalog is a page,
`/dev/components`, that shows every component in every state. It is only included in development
builds, or when `T1SCOUT_COMPONENT_CATALOG=1` is set, and is excluded from release builds.

Rules:

1. Before starting UI work, check the catalog for what you need.
2. If a building block is missing, it gets **its own issue and PR**: component, catalog entry,
   component tests and screenshots, with no feature code.
3. Feature work only assembles catalog components. No one-off styled elements inside features.

This keeps the UI consistent and maintenance small.

## Testing

- **Component tests:** Vitest browser mode, one spec per component, covering each state shown in the catalog.
- **Page tests and screenshots:** pages render against a **mocked typed API client** that returns fixture
  data in the exact API format, so every page can be rendered and screenshotted quickly without a server.
- **End-to-end (few):** Playwright against the real binary with a seeded temporary SQLite database,
  only for flows mocks can't prove (import, login, uploader → chart update).

Screenshots cover light/dark, English/Polish and mobile/desktop where relevant, and go into the PR.

## i18n and units

- Every user-visible string uses a translation key with `en` and `pl` values. CI fails on missing keys.
- Glucose values are stored in mg/dL and displayed in the user's unit (mg/dL or mmol/L) via one shared formatter.
