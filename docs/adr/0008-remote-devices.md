# 8. Remote devices

**Status:** accepted

## Context

Talking from a phone is useful, but whoever connects controls the computer. Browsers only release the microphone over HTTPS.

## Decision

- A web page instead of an application, off by default and limited to private addresses.
- Pairing needs a code shown on the computer, valid once for five minutes and for five attempts. The device key lives in an `HttpOnly` cookie, and the computer keeps only its hash.
- The computer has its own certificate authority, constrained to private networks. Installing it once removes the browser warning, and a stolen key could not impersonate public sites.
- The answer plays on the device that asked, and confirmations are only valid from there.

## Consequences

The first visit shows a certificate warning. Only one request is handled at a time.
