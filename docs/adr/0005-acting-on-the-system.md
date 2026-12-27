# 5. Acting on the system

**Status:** accepted

## Context

Requests are vague, transcription makes mistakes, and some actions cannot be undone.

## Decision

- `Tool::resolve` turns "o contrato" into one exact item before the question. Risk, confirmation and execution use that same item, and its identity on disk is checked again.
- In doubt between similar items, destructive actions refuse to act.
- Tools report success only after observing the effect.
- Every action is recorded before it runs. If the record fails, a confirmed action does not run.
- Free commands are always confirmed and run in their own systemd unit, without privileges, with limits of time, memory and output, and without access to protected directories. A blocklist adds another layer.
- Packages come only from the distribution's repositories. Polkit asks for the password.

## Consequences

The blocklist can be bypassed. The confirmation and the sandbox are the real protections. The service itself cannot use `NoNewPrivileges`, because polkit would not be able to ask for the password.
