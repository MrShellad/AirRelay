# GPUI Windows backend

This is the crates.io source for `gpui-pre-windows` 0.3.12, based on Zed commit
`d2a4fb6ded7c470be25d1541281da3882495b65b`. It retains the upstream
Apache-2.0 license.

AirRelay patches the pinned DirectWrite backend to keep bidirectional glyph
placement and preserve the mapping from shaped glyphs to source text. Remove
the workspace patch once the pinned registry backend provides equivalent
right-to-left rendering and passes the Arabic and mixed-text regression tests.
