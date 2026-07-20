# 1. Record architecture decisions

Status: Accepted
Date: 2026-07-20

## Context

The project makes decisions that are expensive to reverse later. Without a
record, the reasons get lost and old choices get re-argued.

## Decision

We keep Architecture Decision Records in `docs/adr/`, numbered in order. Each
one is short: context, decision, consequences. Once merged, an ADR is not
edited; a change of mind means a new ADR that supersedes the old one.

## Consequences

There is a written trail of why the project is built the way it is. It doubles
as material for the devlog.
