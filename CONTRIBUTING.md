# Contributing to oxiguitar-mobile

Thank you for helping. Pull requests are welcome from anyone; the maintainer,
Mateus Rocha de Paula ([@mateusrdp](https://github.com/mateusrdp)), reviews them.
This repository is part of OxiGuitar and follows
[its contributing guide](https://github.com/mateusrdp/oxiguitar/blob/develop/CONTRIBUTING.md)
(code standards, file headers, test files, design principles). What follows
is the part every pull request meets first.

## Branches and pull requests

- `develop` is where work lands. Branch from it and open your pull request
  against it.
- `main` holds released work. Only the maintainer merges into it and tags
  releases.
- Feature branches are squash-merged into `develop`; `develop` is merged
  into `main` with a merge commit.
- CI must be green. The `ci-success` check sums up every other job.
- CI doesn't test changes to documents ([what CI tests, and when](https://github.com/mateusrdp/oxiguitar-packages/blob/main/docs/manual/src/how-it-works.md#what-ci-tests-and-when)).

## Tests for every feature

Every feature has tests, and a row on the manual's Features page
(`docs/manual/src/features.md`) naming them. A pull request that adds or
changes a feature, or a plugin, adds or updates both. Before opening it, run
`python3 scripts/test-all.py`: everything must pass. CI checks the Features
page on every system it tests; the full run, on your corpus
(`--corpus DIR`) and the newest OxiGuitar release, is yours.

You keep the copyright on what you contribute.
