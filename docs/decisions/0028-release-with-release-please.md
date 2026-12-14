# 0028. Release with release-please from conventional commits

Status: Accepted

## Decision

[release-please](https://github.com/googleapis/release-please) opens a Release PR from the commits on `main`, and merging it creates the tag and a draft GitHub Release. The same workflow builds the archive and the Decky plugin zip, uploads them to the draft and publishes it. Versions, tags and `CHANGELOG.md` are not edited by hand. Pull requests are squash-merged and the pull request title is the commit, so the title must be a conventional commit (`type(scope)!: description`); `!` marks a change that breaks profiles or the install.

## Why

The manual flow (edit `Cargo.toml`, tag, push) forgot `Cargo.lock`, the plugin version and the changelog, and let versions drift. The Rust updater of release-please fails on a workspace that inherits `version.workspace = true`, so the version is written by generic file updaters (`Cargo.toml`, `decky-plugin/package.json`) and `Cargo.lock` is refreshed by a workflow step. Releases created with the default token do not start other workflows, so the build runs in the same workflow instead of on the tag, and no personal token or app is needed.

## Cost

The changelog takes release-please's sections (Added, Fixed, Performance) instead of hand-written Keep a Changelog entries. A bad pull request title becomes a bad entry, so it is checked in CI. Before 1.0 a breaking change raises the minor version (`bump-minor-pre-major`).

## Revisit if

Release PRs need CI runs that the default token cannot give, or the changelog needs a hand-written format.
