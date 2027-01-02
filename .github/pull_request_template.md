<!--
PR title must be a Conventional Commit, e.g. `feat(api): add v1 entries endpoint`.
This description becomes the squash commit body on `staging`: write it for someone reading history a year from now.
-->

Closes #

## What

<!-- What changes, in a few sentences. What does a user or client see differently? -->

## Why

<!-- The problem or goal. Link the issue, docs or Nightscout behaviour this follows. -->

## How

<!-- The approach and key decisions. Alternatives considered and why they were rejected. Files/modules to look at first. -->

## Testing

<!-- What was tested and how. Commands run, new tests added, compatibility cases covered. -->

- [ ] Unit / component tests added or updated
- [ ] API compatibility cases added or updated (if API behaviour changed)

## Screenshots

<!-- Required for UI changes: pictures of the changed states (before/after, desktop light and phone dark), made with
`mise run screenshots:web <spec…>` (docs/process/ui.md). No UI change: one line "No visual change: <why>". -->

## Security and privacy

<!-- Auth, permissions, input handling, data exposure, audit logging. Write "None" only if truly none. -->

## Checklist

- [ ] No secrets, tokens or real health data in code, fixtures, screenshots or logs
- [ ] UI uses existing catalog components (new components were added in their own PR)
- [ ] All user-visible text is translated (en + pl)
- [ ] Docs updated (API docs, ADRs, user docs) where behaviour changed
