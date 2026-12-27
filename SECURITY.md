# Security policy

Daemon can control your computer, so security reports are taken seriously.

## Supported versions

Only the latest release and the `main` branch receive fixes.

## Reporting a vulnerability

Use [private vulnerability reporting](https://github.com/teteudeveloper/daemon/security/advisories/new). Do not open a public issue.

Include the version, the steps to reproduce and the impact you foresee.

## In scope

- Running a risky action without a confirmation
- Reading or changing protected directories
- Accessing the page without pairing, or from outside the local network
- Sending audio, transcripts or memories out of the computer
- Instructions in files or web pages that lead to an action

## Known limits

- With the microphone on, anyone nearby can make requests. Risky actions still need a confirmation, which is a word anyone can say.
- Whoever has access to your user account has access to the memories.
- The command blocklist is an extra layer and can be bypassed.
