# Conventions

How this repo works. Keep it simple.

## Layout

One repo, five directories:

- `firmware/`: Rust firmware for the nRF52840
- `app/`: companion configuration app
- `shared/`: code shared between firmware and app
- `hardware/`: parts list and enclosure
- `docs/`: documentation and architecture decisions

## Commits

Conventional Commits: `type(scope): summary`.

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `ci`.
Scope is the area touched, e.g. `firmware`, `docs`, `hardware`.

```text
feat(firmware): read BMP280 over I2C
docs(adr): record the choice of Embassy
```

## Branches

Work on short-lived branches, open a pull request into `main`. CI must pass
before merge.

## Architecture decisions

Non-trivial choices are recorded as ADRs in `docs/adr/`, numbered in order.
Copy the format of an existing one: context, decision, consequences. Once
merged, an ADR is not rewritten. If a decision changes, add a new ADR that
supersedes it.

## Devlog

Each milestone gets a devlog entry in `docs/devlog/`: a short write-up plus a
video or GIF of the result.

## Docs

Documentation lives in the repo and is built with MkDocs. The config is in
`mkdocs/`, so run it with `-f`:

```bash
mkdocs serve -f mkdocs/mkdocs.yml
mkdocs build -f mkdocs/mkdocs.yml --strict
```

The strict build must pass, so keep new pages in the nav and links valid.

## Rust

`cargo fmt` and `cargo clippy -- -D warnings` before pushing. Return `Result`
from anything fallible; no `unwrap`/`expect` in firmware.
