# Changelog

All notable changes to Chatwoot Desktop are recorded here. Versions follow [Semantic Versioning](https://semver.org/): patch releases fix bugs, minor releases add features, and the major version stays at 0 while the Chatwoot API contract (4.20.3) may still change compatibility.

## [Unreleased]

## [0.3.0] - 2026-12-20

Identical in code to 0.3.0-rc.3.

### Added

- While alerts are on, the app icon shows how many conversations have an alert not yet read, and on macOS the Dock icon keeps bouncing until the app is opened. Leaving the app with alerts still unread starts the bouncing again. The count clears when each conversation is read in the app or in Chatwoot. Windows has no icon count.

## [0.2.0] - 2026-12-20

### Added

- Each release package is accompanied by a .sha256 checksum file.
- On an account's first sign-in the app asks the system for notification permission once and, if granted, turns on alerts without sound or content preview. On macOS this also makes the app appear in System Settings → Notifications.

### Changed

- The queue shows at most 300 conversations; use search, filters or inbox to reach others. Returning to an account restores the position up to that limit.

## [0.1.0] - 2026-12-17

First stable release, identical in code to 0.1.0-rc.20. The GitHub release includes an ad hoc signed macOS universal app. For Linux and Windows, build the app as described in the README.

### Added

- Agent sign-in with two-factor authentication, an optional saved session in the system credential store, and account switching.
- A queue with server search, inbox and status filters, unread-first ordering, and contact details with conversation history.
- Replies and private notes with WhatsApp formatting, quotes, reactions, edits, deletion, attachments up to 40 MiB, audio recording and video streaming.
- Recovery after reconnection without duplicate messages, plus checks for sends whose delivery is uncertain.
- Desktop alerts on Linux, macOS and Windows for every incoming message, for Chatwoot notices (assignment, mention, new conversation and missed SLA, following the push notifications selected in the agent's Chatwoot profile), or for both without repeating the same message. Each alert title names its type and conversation, and the personal notice count updates live.
