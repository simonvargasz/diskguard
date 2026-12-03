# Changelog

## Version 1 (`v0.2.0`) — 2026-12-03

**DiskGuard Version 1 is complete.**

- Native cross-platform SSD margin monitor & deduplicated storage analyzer for **Windows & Linux** (`100% Rust`, `0% .NET`).
- Responsive 7-tab mouse-first TUI (`Overview`, `Programs`, `Caches`, `Explorer`, `Activity`, `Diagnostics`, and full-width interactive Braille `History`) with 3 RGB gradient themes (`NightCold`, `WarmCream`, `CrimsonDark`), adaptive ASCII logo, and live `EN / ES` language switching.
- Real-time disk I/O & folder lock task viewer (`rstrtmgr.dll` / `/proc`), physical SSD/HDD & USB diagnostics, recent-write inspection, and persisted `history.jsonl` / `audit.jsonl` tracking.
- Deterministic JSON CLI and **12-tool AI MCP server** (`diskguard mcp`) built with strict neutrality (`--dry-run` / `apply: false` by default and protected OS path guards).
