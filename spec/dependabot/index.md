# Dependabot

Enable GitHub Dependabot dependabot_security_updates at the repo level. 

Enable GitHub Dependabot .github/dependabot.yml for scheduled update PRs.

## Merge gate

Dependabot proposes updates, and `cargo deny check`
([`schematron/deny.toml`](../../schematron/deny.toml)) decides whether a
dependency may land. CI runs it on every push and pull request. It rejects a
crate with a RustSec advisory, a yanked version, a license outside the
allow list, a wildcard requirement, or a source other than crates.io. A new
license goes into the allow list in the same change as the dependency that
brings it in.

## GitHub Actions

Pin external actions in CI and the Pages workflow to full commit SHAs.
Keep the release tag or branch in a comment for reviewers. Verify an
update against the action's own repository before merging.

[Dependabot checks the root workflows](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference#directories-or-directory).
Review the nested Pages workflow in this monorepo when updating shared
actions. The crate's documentation audit checks both directories for pins.

## Open work

As of 2026-12-22, Dependabot alerts are off for this repository, so security
updates have nothing to act on
([E24](../../tasks.md#audit-2026-12-22)). The maintainer needs to turn on alerts
and secret scanning, and require the CI checks on `main`.
