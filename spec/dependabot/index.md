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

## Repository settings

These settings of `schematron-rust/schematron-rust` are on since 2026-12-23. They
live on GitHub, not in this repository, so a change to them leaves no commit:

- Dependabot alerts, which security updates act on.
- Secret scanning, with push protection: GitHub refuses a push that holds a
  credential it recognizes.
- Two rulesets for `main`. Nobody may force-push to it or delete it. The CI
  checks must pass, except the macOS one, which often waits for a runner. A
  repository administrator can bypass the second ruleset, because a release
  pushes a merge to `main` and CI runs on it afterwards;
  [`bin/check-release`](../release-process/index.md) then requires that run to
  pass before anything is published.

The required checks are listed by name. After renaming or adding a job in
`ci.yml`, change the list too, or pull requests wait for a check that no longer
exists.

To read the settings:

```sh
gh api repos/schematron-rust/schematron-rust/rules/branches/main
gh api repos/schematron-rust/schematron-rust -q .security_and_analysis
gh api repos/schematron-rust/schematron-rust/dependabot/alerts
```
