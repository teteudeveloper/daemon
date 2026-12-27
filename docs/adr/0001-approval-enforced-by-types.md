# 1. Approval enforced by types

**Status:** accepted

## Context

A language model chooses tools that can delete files or shut the computer down. A forgotten check would be enough to run one of them without consent.

## Decision

`Tool::execute` takes an `ApprovedAction`. Only the `approval` module of the domain creates it, either for a safe action or after an explicit confirmation. It holds the final arguments, cannot be cloned and is consumed when used. Text reaches the synthesizer the same way, through `SpeakableText`.

## Consequences

Skipping the confirmation does not compile. Safety still depends on each tool assessing its own risk correctly. The model has no way to confirm anything.
