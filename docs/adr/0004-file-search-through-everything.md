# 4. File search through Everything

Date: 2026-12-26. Status: accepted.

## Problem

Instant results over millions of files need an index. Reading the NTFS master file table needs administrator
rights, which Monet must not require.

## Alternatives

- Own index from directory walks and change notifications: slow first run, high memory, weeks of work.
- Windows Search index: documented, but covers only some folders by default and is slower.
- Everything by voidtools, through its documented window-message interface (chosen).

## Decision

Monet asks a running Everything and shows its hits after local re-ranking. Without it, search covers apps,
settings and the calculator, and Settings says why files are missing.

## Trade-offs

An optional dependency on a closed-source program. Replies are untrusted input and are bounds-checked.

## Migration

`FileSearch` hides the source. A Windows Search or own index can replace it behind the same three methods.
