# 0033: Main is the unstable line, and only tested snapshots of it are published

Status: accepted (2026-12-22), amended (2026-12-24)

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

## Amended (2026-12-24): the merge queue
On 2026-12-24 one PR gave a Windows game to a scenario that only `main` ran, and another gave every scenario a memory limit. Each passed alone, and together they broke `main`. Compiling each PR with `main` could not see it. On the day before, 63 PRs were merged, 26 of which changed the image: too many for each to wait its turn and then for an hour of scenarios.

The repository now belongs to an organization, so it has [GitHub's merge queue](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue):

- **A PR is tested on `main` with those ahead of it,** and that commit is the one `main` moves to. Several are tested at the same time.
- **A PR that changes the image waits for every scenario,** not only the first eight, and only in the queue. Before it, a ready PR gets the fast checks and the shell captures. The paths that decide are the same.
- **The job that compiled every ready PR with `main` is gone,** and so are the fast checks after a merge, which would test the same commit again.
- **Snapshots of `main` still cover what the other PRs change** in the assembled image.

The rule of `main` on GitHub sets the queue, and two of its settings are part of this decision:

- **Every entry must pass, not only the last of a group** (`ALLGREEN`). Each is compared with the one ahead to decide whether it needs the image, so a documentation PR behind a failed image PR would otherwise carry it into `main`.
- **A check has 240 minutes to answer.** The time limits of the jobs in a row add up to 145, and they may wait for a runner. An entry that runs out of time leaves the queue.

Three entries are tested at the same time.

A scenario that a PR breaks now shows after it joined the queue, where it delays those behind it, and GitHub does not stop the runs that this makes useless. A PR that is likely to break one therefore runs them by hand first.

## Amended (2026-12-24): few runners
GitHub documents [20 concurrent jobs](https://docs.github.com/en/actions/reference/limits#job-concurrency-limits-for-github-hosted-runners) for the free plan. The repositories had them while a user owned them. From the minute they belonged to the organization, five jobs ran at a time, with up to 43 waiting, then more by degrees, up to nine 40 minutes later. GitHub reported no incident and none of the workflows limits itself. [Another organization](https://github.com/devantler-tech/monorepo/issues/5520) had four or five at a time for most of 2026-12-20, then all of them again, without finding why. The pipeline must do with five when it happens:

- **Snapshots of `main` are taken twice a day** and by hand, no longer at each merge. One takes about 130 minutes of runners, and there were 63 merges in a day. The queue has already played every scenario for the PRs most likely to break one. A defect that only a snapshot shows is found up to half a day later, among more PRs.
- **What takes seconds shares a job.** Each job waits for a runner of its own, so the rules of the repository are one job instead of four, the game host is tested in the job of the cores, and the copy to GitLab is one job for the four repositories.
- **Two sizes of the shell captures share a job,** which compiles the shell once for both. Four jobs of ten minutes become two of about seventeen.

A PR now takes nine jobs for its checks and its captures instead of fifteen, without the two that only gather the results. Once 20 runners are back for good, and the queue does not wait for them, `image` can run after each merge again: its `push` trigger on `main` comes back, and `rust-cache` leaves those runs out of the ones that save.
