# Releasing

A release is a tag `vX.Y.Z` on `main`. The release workflow checks it, builds the command and the stock server for Linux, Windows, and macOS (Intel and Arm), runs each on its own system, and publishes them with `SHA256SUMS`.

## Who decides

The maintainer decides when there is a release. The release itself may be done by an assistant working on this repository, and is done the same way by a person: when the changes under "Unreleased" in the [changelog](../CHANGELOG.md) are worth a version, the assistant proposes one, with its number and what it holds, and makes it only after the maintainer says yes. Nothing is published without that yes.

## The number

Versions are `major.minor.patch`. While the major is 0:

- a change that a program written for the last release may have to follow (anything under "Changed" that breaks one) raises the minor: 0.2.0 to 0.3.0;
- a release of fixes and additions that break nothing raises the patch: 0.3.0 to 0.3.1.

From 1.0.0 on, a change that breaks a program raises the major.

## The steps

1. `main` is green in CI, on every system.
2. The release workflow is run by hand on `main` (Actions, "Release", "Run workflow"; or `gh workflow run release.yml --ref main`). Without a tag it builds and runs everything and publishes nothing. It is green.
3. One commit on `main` sets `version` in `package.json` to the new number, and renames `## [Unreleased]` in the changelog to `## [X.Y.Z] - YYYY-MM-DD`, with a new empty `## [Unreleased]` above it. The README links the new release where it names the latest one. The commit is made as the maintainer, with no other trailer.
4. An annotated tag `vX.Y.Z` on that commit is pushed. Where the assistant works, a tag cannot be pushed, so the maintainer makes it: `git pull`, then `git tag -a vX.Y.Z -m "Skelpy X.Y.Z"` and `git push origin vX.Y.Z`; or on GitHub, Releases, "Draft a new release", a new tag `vX.Y.Z` on `main`, "Publish release", which the workflow then fills with its files and notes. Everything after the tag is the workflow's. The workflow refuses a tag that is not the version in `package.json`, or that the changelog has no section for.
5. When the workflow ends, the release page has the eight files and `SHA256SUMS`, and its notes are the changelog's section. A tag that failed is deleted, the cause is fixed on `main`, and the tag is made again on the fixed commit; a published release is never replaced, and a mistake in one is fixed by the next.
