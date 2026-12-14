---
name: airrelay-coding
description: Apply AirRelay repository coding and review conventions when implementing, refactoring, or reviewing Rust, GPUI, Kotlin, JNI, protocol, or virtual-device code. Skip ordinary Q&A and documentation-only edits.
---

# AirRelay Coding

Before changing or reviewing code, read [coding-standards.md](../../docs/coding-standards.md); consult [architecture.md](../../docs/architecture.md) when changing module boundaries, protocol, media pipelines, or platform adapters.

**Explicitly remind and check decoupling on every code task:** UI → application orchestration → core → protocol; platform and virtual-device integrations implement core-defined ports. Identify any cross-layer dependency, cycle, blocking media callback, or direct UI-to-platform shortcut before accepting the design.

For UI work, do not add strokes, borders, divider lines, or edge strips. Use full surface colors, concentric corner radii, and restrained token-driven lighting (soft elevation shadows for floating surfaces/cards/fader caps and subtle ambient glow for active meters, status dots, and primary actions) for hierarchy, priority, selection, hover, and keyboard focus; preserve readable text and accessible state labels. Follow the UI/UX and token documents for details.

Use official Phosphor Icons assets for functional UI icons, with `fill` as the default weight. Centralize icon names, sizes, colors, and asset versions in the UI layer; do not mix icon libraries or place icons in core, protocol, or real-time media code.

Keep changes within the requested scope. This skill does not authorize driver installation, release, network-service mutation, or edits outside the repository. For documentation-only work, do not run build steps merely because this skill exists.

At handoff, report the decoupling check, the focused verification actually run, and any unverified platform-dependent behavior.
