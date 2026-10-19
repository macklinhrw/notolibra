# Canvas fonts

TrueType copies of the webfonts the Electron app's drawings use (`public/fonts`), so drawing text lays out with the same faces and metrics in both apps. Each `.ttf` is the matching `.woff2` decompressed with fontTools 4 (`TTFont(src); flavor = None; save`), October 18, 2026: glyph outlines, metrics and tables unchanged.

- `ShantellSans-{Medium,MediumItalic,Bold,BoldItalic}.ttf`: Shantell Sans 5.3.0 (Fontsource build, latin), from `public/fonts/ShantellSans-*.woff2`. Copyright 2022 The Shantell Sans Project Authors (https://github.com/arrowtype/shantell-sans). SIL Open Font License 1.1, `ShantellSans-OFL.txt`.
- `Inter-MediumItalic.ttf`: Inter 4.1, from `public/fonts/Inter-MediumItalic.woff2`. SIL Open Font License 1.1 (`crates/app/assets/fonts/Inter-OFL.txt`). Inter's medium, semibold and semibold italic faces are the app's own (`crates/app/assets/fonts`).
