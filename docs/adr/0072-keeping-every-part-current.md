# 0072: Every part is listed, and what depends on Hearth is tried against it

Status: accepted (2026-12-25). Extends [0033](0033-main-is-the-unstable-line.md) (what runs when) and [0042](0042-a-shared-interface-library.md) (applications pinned to a commit of `main`).

## Context
Hearth is made of parts that change without it (cores, Proton, InputPlumber, packages, the actions of CI) and is used by repositories that change apart from it (applications, recipes). On 2026-12-25 a review by hand of all of them found:

- A core seven months behind its upstream, which had fixed heap overflows since; five of its seven patches no longer apply to the current release.
- An application that no longer compiles against `main`: a value added to `Labels` in `hearth-controller`. It is pinned to an earlier commit, so nothing said so.
- A second implementation of the recipe format, in the repository of the community recipes, which refuses `drives`, `[saves]` and three placeholders that Hearth reads.
- No reminder that a pinned version has aged, except for security advisories on crates.

Most parts were current. What was not had one cause: nobody is told.

## Decision
### The list
`parts.toml` lists what Hearth takes from elsewhere and pins. An entry says what cannot be read from the repository: the part's upstream, how a new version is recognised (a tag, a branch, the age of a dated snapshot, or nothing, with the reason), which images hold something built or taken from its source, and what shows that it works. It never repeats a version: `cargo xtask parts list` reads each from the files that pin it.

`cargo xtask parts check` fails if a core, a library or a patch is in no entry, if a version is not where its entry says, or if a file of `.github`, `image`, `tools`, `cores` or `libraries` names a commit or a digest that no entry accounts for. What is copied into the repository (pictures, sounds, shaders) has its origin beside it instead. It needs no network and runs in the fast checks. A version pinned by its number alone, such as that of Qt in CI, is in the list but would not be missed: only a review can ask for its entry. Crates are left out: `Cargo.lock` lists them and `cargo deny` watches them.

### Formats have one reader
A format of `protocols/` is read by one crate. Another repository checks its files with that crate's program, `hearth-recipe` for recipes, at a pinned commit, and keeps only the rules that are its own. Once a first version is released, a change that refuses a file accepted before raises the `format` of that file; the files of each format that was released stay in the tests.

### Consumers are tried against `main`
- **Each night, by the consumer.** A repository that depends on Hearth builds and tests itself with the crates of `main` in place of its pinned ones, with Cargo's `[patch]` given on the command line, and checks its files with the readers of `main`. It is one job with a limit of 30 minutes, tests included and packages left out. A failure opens an issue there, or adds to the open one, and the next run that passes closes it. Hearth does not know who its consumers are: a repository joins by adding the workflow.
- **Before the merge, for the community recipes only.** A pull request that changes the recipe format checks them in the job `lint`, at a commit of their repository pinned here: at its `main`, a merge there could fail an unrelated entry of the queue. A change that refuses a recipe accepted before moves the recipes first, then the pin, in the pull request of the change.

Moving to a newer commit stays a deliberate change in each repository.

### The watch
Once a week, `cargo xtask parts watch` compares each part with its upstream, tries the patches on the newest version, and reports those that no longer apply and those that upstream has. It has a workflow of its own, one job with a limit of 20 minutes, and keeps one issue: rewritten when the report changes, with a comment to say so, and closed when nothing is late. Nothing is updated by itself: a new version comes in a pull request with the tests of any other.

## Alternatives rejected
- **An inventory with the versions in it**: a second owner for each, wrong at the first update.
- **Renovate or Dependabot**: they know crates and actions, not the commit of a core with patches, a snapshot of Arch or an archive with its SHA-256, and open a pull request for each new version, on runners that are already short.
- **Hearth starts the tests of its consumers**: needs a token that can write to each, and a list of them here.
- **Every consumer on every pull request**: minutes of a runner each time, for a break that the next morning's issue tells as well.

## Consequences
- A commit, a digest or a patch cannot be added without an entry that says what it is and how it is kept current.
- A break in a consumer is known the next day, not before the merge. Scheduled runs can be late by hours.
- One short step more in the fast checks; one job each night in each consumer; one each week here.

## What would change it
Consumers that are not the project's own, or that release against a stable interface: the shared crates would then need versions.
