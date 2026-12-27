# 9. Speaker recognition

**Status:** accepted

## Context

The conversation is open, so the assistant answered anyone near the microphone, including a television.

## Decision

- The user teaches their voice by asking for it. Until then, everyone is answered.
- CAM++ turns each utterance into 192 numbers, compared with the average of about 12 seconds of speech. It runs on the processor.
- The similarity must reach 0.45, or 0.30 for utterances under 1.5 seconds. In recordings of three people, the same voice scored 0.73 to 0.82 in long utterances and different voices at most 0.42. In 1.5 second clips, different voices stayed at or below 0.34, while one clip of the right person scored only 0.27.
- An unknown voice cannot make requests, interrupt or confirm. If the comparison fails, the voice is treated as unknown.
- Only the numbers are saved, in `voice.json`, readable by the user alone. The service refuses to start if that file is damaged or the model is missing, instead of answering everyone again.
- Paired devices are not checked, because pairing already identifies them.

## Consequences

This filters the people around, but it is not authentication: a recording or a similar voice can pass. Very short utterances from the right person are sometimes ignored and need to be repeated.
