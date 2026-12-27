# 6. Memory

**Status:** accepted

## Context

An assistant that remembers is useful only if it can be trusted with what it keeps.

## Decision

- The current conversation stays in RAM. When it ends, its summary goes to SQLite.
- "Lembra que..." keeps the exact words of the user, without the model.
- The model may propose facts at the end of a conversation, but only literal quotes from the user are accepted.
- The store itself refuses passwords, tokens and card numbers.
- Forgetting overwrites the content on disk.

## Consequences

The database is readable only by the user, but it is not encrypted.
