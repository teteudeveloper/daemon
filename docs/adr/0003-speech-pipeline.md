# 3. Speech pipeline

**Status:** accepted

## Context

A fixed silence before answering is either too short for someone thinking or too long for a simple command.

## Decision

- Transcription begins at a pause of 0.2 seconds and is dropped if the person goes on.
- The words decide how long to wait: 0.45 seconds for complete requests, 0.9 for sentences that could go on, 1.5 for long accounts and the configured limit for unfinished ones.
- The first long sentence is synthesized in two parts, so that the voice starts earlier.
- Erinome, a Pocket TTS voice trained only on conversational Brazilian Portuguese, is the default. It runs at several times real time on the processor. Other languages use Supertonic, loaded the first time it is needed. Supertonic and Kokoro remain available for Portuguese.

## Consequences

Commands start in well under a second on the reference machine. The rules for unfinished sentences are specific to Portuguese.
