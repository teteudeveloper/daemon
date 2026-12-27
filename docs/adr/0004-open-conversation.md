# 4. Open conversation and interruptions

**Status:** accepted

## Context

Repeating a wake word in every sentence is tiring.

## Decision

- With the microphone on, everything is a request. Noise and interjections are discarded. `wake.name_required` restores the wake word.
- The microphone stays open while the assistant thinks and speaks, through the echo cancellation of PipeWire, in a process that only exists while needed.
- "Para", an objection or three words interrupt the answer. Reactions such as "aham" do not.
- Muting only stops the capture. The answer goes on.

## Consequences

Televisions and other people can be answered too. Risky actions still need "confirmo".
