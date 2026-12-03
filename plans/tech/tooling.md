# Plan: Build, tooling, and CI

Design: [docs/tech/tooling.md](../../docs/tech/tooling.md)

**Status:** In progress

## Done

- Decided on GitHub Actions.
- Decided CI runs format, lint, tests, and a dependency audit, with no builds for now.
- Decided on four kinds of tests, with depth chosen per topic or milestone.
- Decided hosts build the server and account service from source for now.
- Decided on a docker-compose dev stack and pre-commit checks.
- Wrote the summary in the Design section.

## Next

- Answer the remaining open questions in the design doc.
- Later: decide how client builds are distributed, then revisit CI builds.

## Log

- 2026-12-02: Plan created.
- 2026-12-02: Answered CI service, CI checks, testing approach, server distribution, client distribution (deferred), and local tooling. Wrote the summary.
