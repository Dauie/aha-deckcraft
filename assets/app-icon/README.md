# Aha Limelight channel icons

The Aha artwork is original work by Aha Studio contributors, MIT OR Apache-2.0.
See `NOTICE`, `ATTRIBUTION.md` and `nightly-provenance.json`. Trademark rights are reserved.
The historical source paths are not installation names. Install only the matching
`com.ahaos.studio.limelight` or `com.ahaos.studio.limelight.nightly` icon and executable from the same edition.

The stable inputs are the approved RGBA exports, including the native 1024 square.
Windows uses nine PNG frames including 20 and 40. Apple uses eleven ICNS slots
from an 824 square centered at (100, 100) within a transparent 1024 square.
Nightly multiplies final RGB by 0.8, rounding to the nearest integer, without changing alpha.
The channel-specific 256 theme icons are in `hicolor/256x256/apps`.

For a read-only comparison use `python3 -IB packaging/aha_icons.py` from the repository
root with Pillow 12.1.1. Do not run historical regeneration instructions on these assets.
