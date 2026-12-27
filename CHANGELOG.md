# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org).

## [Unreleased]

### Changed

- The phone page is centered on large screens and is operated only by voice
- The orb on the phone page is drawn with lines of light that keep moving and follow the voice

### Fixed

- Questions in English, Spanish and Italian were sometimes answered in Portuguese
- A command that failed after being confirmed was proposed again and again
- "confirmo" said together with the end of the question was ignored
- "sim, confirmo" and "confirma" are understood
- Commands that do not exist are refused before asking for a confirmation

## [0.1.0] - 2026-12-27

### Added

- Voice conversation in Brazilian Portuguese, with answers in English, Spanish and Italian
- Direct commands for applications, files, volume, media, power and packages
- Confirmation by voice for risky actions, and an audit log
- Local language model through Ollama, with tools
- Conversation and permanent memory
- Reminders and timers
- Routines, with several requests in one phrase
- Speaker recognition, to answer only the voice it was taught
- Web search and weather
- On-screen indicator
- Page for phones and other computers in the local network
- `daemond set` to change settings
- Lighter models for computers without a dedicated graphics card
- Fixed set of requests to measure the language model
- Agenda by day
- Settings screen, on the phone and on the computer
- Plugins described in a small file
- Requests and answers in English, Spanish and Italian
