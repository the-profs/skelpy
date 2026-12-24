# Releasing

A release is a tag `vX.Y.Z` on `main`. The release workflow checks it, builds the command with cargo on each system, Linux and macOS on Intel and on Arm and Windows, runs the tests, the conformance suite, and the command there, builds the stock server for each system from the commands of all, runs each on its own system, and publishes them with `SHA256SUMS`. CI does not run on macOS, so the release runs there its lints and `install.sh` too. `install.sh` and `install.ps1` install the command from it.

## Who decides

The maintainer decides when there is a release. The release itself may be done by an assistant working on this repository, and is done the same way by a person: when the changes under "Unreleased" in the [changelog](../CHANGELOG.md) are worth a version, the assistant proposes one, with its number and what it holds, and makes it only after the maintainer says yes. Nothing is published without that yes.

## The number

Versions are `major.minor.patch`. While the major is 0:

- a change that a program written for the last release may have to follow (anything under "Changed" that breaks one) raises the minor: 0.2.0 to 0.3.0;
- a release of fixes and additions that break nothing raises the patch: 0.3.0 to 0.3.1.

From 1.0.0 on, a change that breaks a program raises the major.

## The steps

1. `main` is green in CI, on Linux and Windows.
2. The release workflow is run by hand on `main` (Actions, "Release", "Run workflow"; or `gh workflow run release.yml --ref main`). Without a tag it builds and runs everything and publishes nothing. It is green. This is where macOS is held, so a fault of macOS alone shows here: it is fixed on `main`, and the workflow is run again.
3. One commit on `main` sets `version` in `[workspace.package]` of `Cargo.toml` to the new number, with `Cargo.lock` and the cases that say the version (`conformance/cases/flows/command/help`) written again, and renames `## [Unreleased]` in the changelog to `## [X.Y.Z] - YYYY-MM-DD`, with a new empty `## [Unreleased]` above it. The README links the new release where it names the latest one. The commit is made as the maintainer, with no other trailer.
4. The release workflow is run by hand on `main` with the version: `gh workflow run release.yml --ref main -f version=X.Y.Z`. It checks that the version is the one of the workspace and of the changelog and is not released already, tests and runs everything again, and only then makes the tag `vX.Y.Z` on the commit it tested and publishes. A tag `vX.Y.Z` pushed by hand starts the same release.
5. When the workflow ends, the release page has the ten files, the command and the stock server of each of the five systems, and `SHA256SUMS`, and its notes are the changelog's section. A tag that failed is deleted, the cause is fixed on `main`, and the tag is made again on the fixed commit; a published release is never replaced, and a mistake in one is fixed by the next.
