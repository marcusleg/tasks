# Dependency updates

Dependabot opens the update PRs (`.github/dependabot.yml`). Minor and patch updates merge themselves (`.github/workflows/dependabot-auto-merge.yml`). What stays open needs a review: every semver-major update, plus the `drizzle` group, whose 0.x minors break like majors.

The `review-and-merge-major-updates` skill reviews the open major updates. The `drizzle` group's PR is not a major update to it: give it that PR's number.

## Couplings

Packages that only move together. A PR that moves one takes the others along in the same PR; close Dependabot's separate PRs for them once it lands.

- **Node runtime**: `FROM node:<major>-slim` (every stage in `Dockerfile`), `node-version` in `.github/workflows/ci.yml`, `engines.node` in `package.json`, the `@types/node` major and "Requires Node <major>" in `README.md`. Take only even (LTS) Node majors; close a PR proposing an odd one with a comment saying so. A lone `@types/node` major is the same upgrade: do the whole runtime or close it.
- **Drizzle**: `drizzle-orm` and `drizzle-kit` (Dependabot groups them). After the upgrade run `npm run db:generate`: it must produce no new migration. A new migration or a rewritten `drizzle/meta` snapshot means the generator changed; commit only what the upgrade guide calls for and explain it in the PR.
- **Svelte toolchain**: `svelte`, `@sveltejs/kit`, `@sveltejs/vite-plugin-svelte`, `@sveltejs/adapter-node`, `vite`, `vitest`, `svelte-check`, `eslint-plugin-svelte`, `prettier-plugin-svelte`. Their peer ranges pin each other; `npm ls` must report no invalid peers.
- **Lint toolchain**: `eslint`, `@eslint/js`, `typescript-eslint`, `eslint-config-prettier`, `typescript`.
- **better-sqlite3** is native: the `Build and push image` check proves it still compiles in the Docker image.

## Verifying an upgrade

An upgrade can break anything, so all four run, not only the affected tests:

```sh
npm run lint && npm run check && npm test && npm run test:e2e
```

A failure is a missed breaking change.

## Dependabot's branch

Once anyone else pushes to its branch, Dependabot stops rebasing it. Resolve conflicts yourself: `@dependabot recreate` would discard those commits.

An upgrade that can't land now (a peer hasn't released support yet, the migration is a project of its own) gets a comment naming the blocker. The user decides whether it stays open or Dependabot is told `@dependabot ignore this major version`.
