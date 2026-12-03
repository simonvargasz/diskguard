# Security Policy

## Copyright & Access Reminder

This software is **proprietary — All Rights Reserved** (`LICENSE`). Only GitHub forks/clones made exclusively to submit Pull Requests for upstream review and responsible security reporting are permitted; no rights to copy, redistribute, or independently reuse source code, concepts, or binaries are granted.

## Supported Versions

| Version | Supported |
|---|---|
| `0.2.x` | Yes |
| `< 0.2.0` | No (upgrade required) |

## Built-In Safety Controls

- **Read-Only Telemetry by Default:** Status, scans, diagnostics, activity sampling, and history inspection never modify user data (except the explicit user-triggered Quick R/W Benchmark, which writes and RAII-cleans a temporary file on demand).
- **Dry-Run Cleanup Default:** Both CLI (`diskguard delete`) and MCP (`delete_items`) default to dry-run (`apply: false`). Explicit entry IDs and explicit confirmation are mandatory for mutations.
- **Protected Path Enforcement:** Core OS directories (`C:\Windows`, `/etc`, `/usr`, `/boot`, credentials, IDE configs, and `ignored_paths`) are rejected by core validators across TUI, CLI, and MCP.
- **Audit Logging:** Executed deletions record structured events to `audit.jsonl`.

## Reporting a Vulnerability

If you discover a security or path-validation bug, please **do not open a public issue** with exploit details. Email details confidentially to:

- **Contact:** `simon.vargas@usm.cl`

Include steps to reproduce, affected OS/platform, and potential impact. You will receive an acknowledgment as soon as possible.
