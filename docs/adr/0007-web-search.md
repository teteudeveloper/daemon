# 7. Web search

**Status:** accepted

## Context

A small model answers recent or factual questions from memory, with confidence and often wrongly.

## Decision

- Questions about recent things and facts are searched before the model is consulted.
- Sources are ones that accept programs without an account.
- Questions with secrets, e-mail addresses or long numbers are refused.
- Results are data. After reading them, the model cannot search again, and it only uses tools if the request itself asked for an action.

## Consequences

Only the question leaves the computer. Shop prices and niche subjects are poorly covered.
