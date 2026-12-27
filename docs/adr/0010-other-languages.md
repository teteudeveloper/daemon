# 10. Other languages

**Status:** accepted

## Context

The rules that understand requests, and the answers of the tools, are written in Portuguese. Writing them again for each language would multiply the code to maintain.

## Decision

- Requests in English, Spanish and Italian are translated to Portuguese by the local model and go through the same rules. Very common ones have fixed translations.
- Answers are translated before being spoken. A translation that loses a quoted name, a path or a number is dropped, and the answer is given in Portuguese.
- The model never decides a confirmation. Each language has one fixed word: "confirm", "confirmo" or "confermo". The words in the settings keep working.
- The language comes from the speech, even in sentences of one second. The small model settles the clear cases, and the main one decides the others. Common words correct a strong accent and tell the language of written requests.

## Consequences

A new language needs a voice, a list of common words and a few fixed phrases. Requests in other languages take about one second longer, and depend on the language model.
