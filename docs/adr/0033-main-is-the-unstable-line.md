# 0033: Main is the unstable line, and only tested snapshots of it are published

Status: accepted (2026-12-22)

## Context
Every PR waited for its own image and VM scenarios ([0005](0005-four-level-cloud-validation.md)), on a free plan of 20 concurrent jobs. With 24 PRs open, jobs often waited longer for a runner than they ran.

Of the 28 image runs that failed on 2026-12-21 and 2026-12-22, 7 were of the PR that built the image, 8 of the package archive stalling and 11 of two defects that `main` had too. One was a compilation error that the fast checks of the same commit also found, and one came from a PR that changes the image. None was the first sign of a defect in a PR that leaves the image alone. The shell captures, which need no image, found a broken layout and a sandbox that kept games from starting.

Projects of this kind share one answer. [openSUSE Tumbleweed](https://news.opensuse.org/2016/02/17/tumbleweed-waits-for-workers/) tests a snapshot of its development line with openQA, before it is released. [Google](https://research.google/pubs/what-breaks-google/) runs a selection of tests before a change is submitted and everything it affects on batches of submitted changes. [Rust](https://forge.rust-lang.org/release/rollups.html) tests small PRs together.

## Decision
- **`main` is the unstable line.** A PR merges on its review, its fast checks and, unless it only changes documentation or tools, the shell captures.
- **A PR waits for the image and its first eight scenarios only if it changes how the image is built, started, installed, updated or tested,** or how the compositor drives real displays. `image.yml` lists the paths. A PR based on another one always waits, because its files leave out those of its base.
- **A snapshot of `main` gets every scenario,** one run at a time, over everything merged since the last one. A PR that repairs a failed snapshot first runs every scenario by hand on its branch.
- **Only a snapshot that passes is published,** as a test build. A stable release is one of those builds, promoted under a version number and not built again. There is no long-lived stable branch.
- **While a snapshot fails, only its fix or a revert is merged.** An issue opened by the run says so. The fix goes first, by a rule of [AGENTS.md](../../AGENTS.md) and not by a lighter set of checks.
- **Each time `main` moves, one job compiles every ready PR with it** and reports on the PR. Two PRs that pass alone may not compile together, as on 2026-12-22.

## Consequences
- A defect that only the assembled image shows can be on `main` for one or two runs. It cannot reach a published build.
- A failed snapshot covers several PRs, and the cause has to be found among them.
- Publishing test builds and the console's update channels are still to be built. Until then the tested image is an artifact of its run, kept for seven days.
- Every image is version 0.1.0 today. To be promoted, and to update one another, test builds need a version of their own that increases with each snapshot.

## Alternatives
- **The image for every PR,** as before: the surest, and the queue sets the pace of the work.
- **A long-lived stable branch,** with fixes carried over to it: worth its cost once a published release has to be repaired without taking the rest of `main`.
- **New binaries put into an image already built:** saves about ten minutes, but tests an image that nobody installs, with other verity hashes and other packages.
- **The merge queue of GitHub,** which tests each PR with those merged before it: offered only to the repositories of an organization.
- **Branches up to date before a merge,** as a rule of the repository: every merge would run every check of every other PR again.
- **A separate, faster set of checks for an urgent fix:** a fix that breaks something else costs more than the minutes saved.

## What would change it
Snapshots that fail often because of PRs that did not wait for the image: the paths that make a PR wait are then widened.
