---
name: release
description: "Cut a release of Tasks: pick the semantic version from what changed since the last tag, bump it through a PR, tag main, publish the image, the CLI binaries and the GitHub Release. Use when the user asks to release, cut or ship a version, or bump the version."
---

A release is a `vX.Y.Z` tag on main. Server and CLI share the version (ADR 0007). The tag push runs two workflows, each refusing a tag that isn't on main or doesn't match its version:

- `Image` (`.github/workflows/image.yml`) checks `package.json` and publishes `ghcr.io/marcusleg/tasks:X.Y.Z` and `:latest`;
- `CLI` (`.github/workflows/cli.yml`) checks `cli/Cargo.toml`, builds `tasks` for Linux x86_64 and aarch64 (musl) and macOS aarch64, and attaches the archives and `tasks-X.Y.Z-sha256sums.txt` to the tag's GitHub Release, creating it as a draft.

The GitHub Release carries the notes and the binaries.

## Versioning

The **contract** is what a self-hoster or a User relies on across upgrades: the environment variables, the image's port, volume and `DATABASE_PATH`, the data in the database, Calendar Link URLs that external calendars subscribe to, and the features themselves. The JSON endpoints under `/api` serve the app's own pages and are not part of it.

- **Major**: upgrading needs action from the self-hoster or breaks something they rely on: an environment variable renamed, removed or newly required; a changed port or volume; a migration that drops data or needs a manual step; Calendar Link URLs that stop working; a feature removed.
- **Minor**: new features, a new Language, a new optional environment variable, and **any new migration** in `drizzle/`. Rolling back an image across a patch is then always safe; across a minor it may not be.
- **Patch**: everything else that ships: fixes, dependency updates, performance, wording.

While the version is `0.x`, a major change bumps the minor (`0.4.2` → `0.5.0`) and gets upgrade notes; minor and patch apply as above. Moving to `1.0.0` is the user's call; propose it, never pick it.

A change **ships** when it reaches the image or the CLI binary (`cli/`, outside its tests). A new CLI command or flag is a feature, like one in the app. When nothing in the range ships (only docs, tests, CI, agent skills), there is no release: tell the user and stop.

## 1. Collect the changes

```sh
git fetch origin --tags
last=$(git describe --tags --abbrev=0 --match 'v*' origin/main)   # fails: first release, use the whole history
git log --first-parent --format='%h %s' "$last"..origin/main
git diff --stat "$last"..origin/main -- drizzle/ .env.example Dockerfile
```

Classify every commit as _major_, _minor_, _patch_ or _not shipped_ against **Versioning**. A subject is a hint, not proof: read the diff (`git show <sha>`) wherever it could hide a contract change, which means any commit touching `drizzle/`, `.env.example`, `Dockerfile`, `src/lib/server/**/config.ts`, `src/hooks.server.ts` or `src/routes/cal/`.

Done when every commit in the range carries a class.

## 2. Pick the version and write the notes

The version is the current one (`package.json`) bumped by the highest class in the range; the first release is `0.1.0`.

Write the release notes for self-hosters and Users, in their words, not the commit's. One line per change, PR number at the end (`(#86)`); fold all dependency updates into one line. Sections, empty ones left out:

```markdown
## Upgrade notes
What a self-hoster must do before or after pulling this version, step by step.

## Features
## Fixes
## Other changes

Image: `ghcr.io/marcusleg/tasks:X.Y.Z`

CLI: `tasks-X.Y.Z-<target>.tar.gz` below, for `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` and `aarch64-apple-darwin`
```

Every major-class change needs an entry under _Upgrade notes_. Save the notes to the scratchpad.

Show the user the version, the reason for it (the change that set the class) and the notes. Go on only with their go-ahead; they may change the version or the notes.

## 3. Bump the version through a PR

```sh
git switch -c release-X.Y.Z origin/main
npm version X.Y.Z --no-git-tag-version   # package.json and package-lock.json
sed -i 's/^version = ".*"/version = "X.Y.Z"/' cli/Cargo.toml   # the CLI follows (ADR 0007)
(cd cli && cargo update --workspace)     # cli/Cargo.lock
git commit -am "Release X.Y.Z"
git push -u origin release-X.Y.Z
gh pr create --title "Release X.Y.Z" --body-file <notes>
gh pr checks --watch
gh pr merge --squash --delete-branch
```

Done when the PR is merged. Its merge commit is the release commit: `gh pr view --json mergeCommit --jq .mergeCommit.oid`.

If commits landed on main between step 1 and the merge, they are in the release: classify them, and if they raise the class, bump again in a new PR; otherwise add them to the notes.

## 4. Tag and publish

```sh
git fetch origin
git tag -a vX.Y.Z <release commit> -m "Release X.Y.Z"
git push origin vX.Y.Z
gh run list --workflow image.yml --branch vX.Y.Z   # then: gh run watch <id> --exit-status
gh run list --workflow cli.yml --branch vX.Y.Z     # then: gh run watch <id> --exit-status
```

Done when both runs are green. The CLI run has left a draft Release with the three archives and the checksums file. Publish it with the notes:

```sh
gh release edit vX.Y.Z --title "X.Y.Z" --notes-file <notes> --draft=false
```

Report the release URL to the user.

A failed `Check release tag` (in either workflow) means the tag is wrong: neither workflow publishes on a failed check of its own, but the other one may have. If no image was published, delete the tag (`git push origin :refs/tags/vX.Y.Z`, `git tag -d vX.Y.Z`) and any draft Release (`gh release delete vX.Y.Z`), fix the cause and tag again. A tag whose image was published is permanent: fix forward with a patch release. A failed CLI build after the checks can be rerun (`gh run rerun <id> --failed`); the upload replaces assets of the same name.
