# Publishing for the monorepo.
#
# Only the site is published elsewhere, because GitHub Pages serves an
# organization site at <org>.github.io only from a repository of that exact
# name. That repository is derived output, not a second source: it is
# regenerated from here and never edited directly.
#
# The crate is deliberately NOT published to a repository of its own. It lives
# here and nowhere else, and `schematron/Cargo.toml` points crates.io and
# docs.rs at its subdirectory of this repository.
#
# `git subtree split` replays the history of the site subdirectory into commits
# rooted at that subdirectory. The last one is pushed to the Pages repo by its
# ID, so no local branch is made or deleted. There,
# .github/workflows/deploy.yml builds and deploys it.
#
# Only committed files are published — a split reads history, not the working
# tree — so gitignored build output cannot leak into the public repo.
#
# `help` is the default target on purpose: a bare `make` must not push.
# Pass FORCE=1 to overwrite a Pages repo whose history did not come from a
# split of this monorepo.
#
# Two targets publish the same directory to the same repo, on purpose:
#
#   make publish       recommended for everyday use. `git subtree split`
#                       first, so a rejected push costs nothing to retry, and
#                       it refuses to run off `main` or with uncommitted
#                       changes under the site directory, or to overwrite
#                       history that didn't come from a split of this
#                       monorepo (without FORCE=1).
#   make github-pages  delegates to bin/make-github-pages, the plain
#                       `git subtree push` one-liner, with none of the
#                       above. It re-derives the split on every run instead
#                       of reusing one, which is slow on a history this
#                       repo's size and only gets slower as it grows. Kept
#                       for parity with generic git-subtree docs that
#                       describe exactly this command; `make publish` is
#                       the one to reach for otherwise.

# Only the literal 1 forces. `publish` stops on any other nonempty value,
# because Make would otherwise read FORCE=0 as true.
FORCE_FLAG   := $(if $(filter 1,$(FORCE)),--force,)
GPG_KEY_ID   ?= 82BF111F447042D14B08AF68D2724C1A0E3153FD
NAME         := schematron-rust
PREFIX       := $(NAME).github.io
REMOTE       := pages
URL          := git@github.com:schematron-rust/schematron-rust.github.io.git

.PHONY: help publish github-pages test-benchmarks test-coverage ci-minimum-supported-rust-version smoke test-changed ci-fast test-ci-local install-hooks dist-plan dist-build dist-apt container-build container-test container-test-registry container-scan container-bundle container-test-independence

help:
	@echo "make smoke         run the fast local CI gate (bin/ci-local --smoke)"
	@echo "make test-changed  run checks for changed scopes only (bin/ci-local --changed)"
	@echo "make ci-fast       run the full Rust local matrix (bin/ci-local --fast)"
	@echo "make test-ci-local run self-tests for bin/ci-local and .githooks/pre-push"
	@echo "make install-hooks configure git core.hooksPath=.githooks"
	@echo "make publish       publish $(PREFIX)/ to the Pages repo (recommended)"
	@echo "make github-pages  publish $(PREFIX)/ via a plain 'git subtree push'"
	@echo "make test-benchmarks  run the Criterion benchmarks"
	@echo "make test-coverage  run all Rust tests and require enough coverage of each crate"
	@echo "make ci-minimum-supported-rust-version  check and test on Rust N-2 (MSRV) and N-1"
	@echo "make dist-plan     inspect the cargo-dist release plan (dist-workspace.toml)"
	@echo "make dist-build    build cargo-dist archives and checksums"
	@echo "make dist-apt TAG=v1.2.3  sign and publish the released binaries to the APT repo"
	@echo "make container-build  build the static FROM scratch OCI image with rootless Podman"
	@echo "make container-test   run locked-down smoke checks against the container image"
	@echo "make container-test-registry  verify push and pull-by-digest against loopback zot"
	@echo "make container-scan   scan the OCI archive with Trivy and check Cargo.lock coverage"
	@echo "make container-bundle export OCI archive, CycloneDX SBOM, and SLSA provenance"
	@echo "make container-test-independence  run all four Podman independence checks"
	@echo ""
	@echo "Add FORCE=1 to overwrite the Pages repo's history (make publish only)."

publish:
	@set -eu; \
		case '$(FORCE)' in \
		  ''|1) ;; \
		  *) echo "error: FORCE must be 1 or unset, not '$(FORCE)'." >&2; exit 1 ;; \
		esac; \
		echo "== $(PREFIX)/ -> $(URL)"; \
		branch="$$(git branch --show-current)"; \
		if [ "$$branch" != "main" ]; then \
		  echo "error: on branch '$$branch'; publish from main." >&2; \
		  exit 1; \
		fi; \
		if [ -n "$$(git status --porcelain -- '$(PREFIX)')" ]; then \
		  echo "error: uncommitted changes under $(PREFIX)/ — commit them first." >&2; \
		  git status --short -- '$(PREFIX)' >&2; \
		  exit 1; \
		fi; \
		if ! git remote get-url '$(REMOTE)' >/dev/null 2>&1; then \
		  echo "Adding remote '$(REMOTE)' -> $(URL)"; \
		  git remote add '$(REMOTE)' '$(URL)'; \
		fi; \
		sha="$$(git subtree split --prefix='$(PREFIX)')"; \
		if git push $(FORCE_FLAG) '$(REMOTE)' "$$sha:refs/heads/main"; then \
		  echo "Published $$sha to $(URL) (main)"; \
		else \
		  echo "" >&2; \
		  echo "Push rejected. $(URL)" >&2; \
		  echo "has commits that did not come from a split of this monorepo. That may" >&2; \
		  echo "be a README created with the repo, or real history from before the" >&2; \
		  echo "monorepo existed. Look before overwriting:" >&2; \
		  echo "" >&2; \
		  echo "    git fetch $(REMOTE) && git log --oneline $(REMOTE)/main" >&2; \
		  echo "" >&2; \
		  echo "To keep that history, archive it onto a branch first:" >&2; \
		  echo "" >&2; \
		  echo "    git push $(REMOTE) $(REMOTE)/main:refs/heads/pre-monorepo" >&2; \
		  echo "" >&2; \
		  echo "Then overwrite:" >&2; \
		  echo "" >&2; \
		  echo "    make publish FORCE=1" >&2; \
		  echo "" >&2; \
		  exit 1; \
		fi

github-pages:
	bin/make-github-pages '$(NAME)' '$(URL)'

test-coverage:
	bin/test-coverage

# Check and test on Rust N-2 (the MSRV) and N-1.
ci-minimum-supported-rust-version:
	bin/make-ci-minimum-supported-rust-version

test-benchmarks:
	bin/test-benchmarks

smoke:
	bin/ci-local --smoke

test-changed:
	bin/ci-local --changed

ci-fast:
	bin/ci-local --fast

test-ci-local:
	bin/test-ci-local

install-hooks:
	bin/install-hooks

dist-plan:
	dist plan

dist-build:
	dist build

# The published packages wrap the released static binaries, the same ones
# .github/workflows/apt.yml installs. Nothing is built from the working tree.
dist-apt:
	@set -eu; \
		if [ -z '$(TAG)' ]; then \
		  echo "usage: make dist-apt TAG=v1.2.3" >&2; \
		  exit 2; \
		fi; \
		debs="$$(mktemp -d)"; \
		trap 'rm -rf "$$debs"' EXIT; \
		bin/build-deb '$(TAG)' "$$debs"; \
		bin/cargo-dist-apt --gpg-key-id '$(GPG_KEY_ID)' --tag '$(TAG)' --deb-dir "$$debs"

container-build:
	bin/container build

container-test:
	bin/container test

container-test-registry:
	bin/container test-registry

container-scan:
	bin/container scan

container-bundle:
	bin/container release-bundle

container-test-independence:
	bin/container test-independence
