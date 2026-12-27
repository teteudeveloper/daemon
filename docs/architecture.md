# Architecture

Daemon is a Cargo workspace organized as a hexagonal architecture. Dependencies always point inwards.

```
apps ──► adapters ──► application ──► domain
  └──────────────────────┘              ▲
                adapters ───────────────┘
```

| Layer | Crates | Rule |
|---|---|---|
| Domain | `daemon-domain` | Types, contracts and pure rules. No I/O and no other project crate |
| Application | `daemon-application` | Behaviour. Knows the contracts, never an implementation |
| Support | `daemon-config`, `daemon-ipc` | Settings and the local protocol |
| Adapters | `daemon-audio`, `daemon-speech`, `daemon-llm`, `daemon-memory`, `daemon-system`, `daemon-web` | Implement the contracts. Never depend on each other |
| Apps | `daemond`, `daemon-orb` | Entry points. Only `daemond` knows every adapter |

`daemon-web` is an inbound adapter, so it depends on the channels of the application layer. The indicator is a separate process that only speaks the protocol of `daemon-ipc`.

## Contracts

| Contract | Defined in | Implemented by |
|---|---|---|
| `SpeechToText`, `TextToSpeech` | `domain::speech` | `daemon-speech` |
| `AudioInput` | `domain::listening` | `daemon-audio` |
| `AudioOutput` | `domain::audio` | `daemon-audio`, and the application for remote devices |
| `LanguageModel` | `domain::model` | `daemon-llm` |
| `MemoryStore`, `ReminderStore` | `domain::memory`, `domain::reminder` | `daemon-memory` |
| `Tool`, `AuditTrail`, `Notifier` | `domain::action`, `domain::audit`, `domain::reminder` | `daemon-system` |

## Guarantees checked by the compiler

- `Tool::execute` needs an `ApprovedAction`. Only `domain::approval` creates one, for a single tool, with fixed arguments, to be used once.
- The synthesizer only takes `SpeakableText`, which only `Normalizer` creates.

Tests in `crates/domain/tests/compile_fail` keep these guarantees from being lost.

```
resolve ─► evaluate ─┬─ safe ──────► ApprovedAction ─► Tool::execute
                     ├─ confirm ───► PendingAction ─► AwaitingAction ─► "confirmo" ─► ApprovedAction
                     └─ forbidden ─► refusal
```

## From speech to answer

```
microphone ─► Silero ─► Whisper ─► assistant controls ─► direct commands ─► tool ─► answer
                                                              │
                                                              └─► language model ◄─► tools
answer ─► Normalizer ─► sentences ─► synthesizer ─► ring buffer ─► speaker
```

- Transcription begins at a pause of 0.2 seconds, and the words decide how much longer to wait.
- Sentences are synthesized in order, and the first one plays while the others are being generated.
- Models and playback run on their own threads. The audio callback only reads a ring buffer: it never allocates, locks or logs.
- While speaking, the microphone goes through the echo cancellation of PipeWire.

## The assistant

`daemon-application::assistant` is a state machine split by responsibility:

| Module | Responsibility |
|---|---|
| `lifecycle` | Controls, deadlines and closing |
| `identity` | Learning and checking the user's voice |
| `listening` | Speech events, transcription and the wake name |
| `requests` | Routing each request |
| `reasoning` | Conversation with the language model |
| `actions` | Running tools and reporting results |
| `confirmation` | Questions and their answers |
| `speaking` | Voice, interruptions and follow-ups |
| `memories` | What is kept about the user |
| `reminders` | Scheduling and announcing |
| `routines` | Several requests with one phrase |
| `remote` | Requests from other devices |

## Privacy

- `Transcript`, `AudioClip` and memories do not reveal their content when formatted for logs.
- Rejected speech is discarded immediately.
- Secrets are rejected by the memory store and masked in the audit log.
