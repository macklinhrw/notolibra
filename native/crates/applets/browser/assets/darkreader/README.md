Dark Reader 4.9.133, unmodified, for the browser pane's dark mode for web pages (`src/dark_reader.rs`; native/README.md, Dark mode for web pages). Copyright 2026 Dark Reader Ltd. Distributed under the MIT License in `LICENSE`.

- `darkreader.js`: the npm package's API build (`darkreader@4.9.133`, https://registry.npmjs.org/darkreader/-/darkreader-4.9.133.tgz, SHA-256 7ce63a583d0961ff719aa97e28554767bd509d7f17508ffcda34570b98b67805, integrity sha512-d3dRGpVgoBnMXl9qfnTuRvrdtO/9e6puFbsDwxfycTwbRNFI+sNX+093h6qnNo4VosyHHUaIXyunDWvbEudTRQ==). The package's `LICENSE` is the file here.
- `dynamic-theme-fixes.config`, `detector-hints.config`, `dark-sites.config`: the extension's site fixes, dark-theme detector hints and built-in dark sites, from the repository at tag `v4.9.133` (commit 92637d8c3fbb210853c005e3f25dbbec46dd21fc, `src/config/`), whose `LICENSE` is identical to the package's. The API build doesn't include them.

SHA-256 of the files as vendored:

```
82619e7a0bcabbea15a91488bc74fd0f9ba8f8f2a1cc67527f78166037cce166  darkreader.js
ac83f41767766f086732dd4ce9e63bf8a3f7efe6f9e95b168ab0670ff53cbb26  dynamic-theme-fixes.config
8c75e6adabd4b41db213503d29c86f9680dc50435a62f9f0faf769e122df2aba  detector-hints.config
dad339cf519c280db8e843b4b4dc247781fe179e90e2335b3d6a8ca2ebfd6d9f  dark-sites.config
f0a5f835174494f8981b2cbb1a34054d4f887a5c865318650d6a17afe1c7850e  LICENSE
```

To update: fetch the new version's tarball with `npm pack darkreader@<version> --ignore-scripts` into an empty scratch folder and the three configs from the matching tag, check the licence, replace these files, update the hashes here and `DARK_READER_VERSION` in `src/dark_reader.rs`, and run `cargo test -p notolibra-native dark_reader` (the wrapper's text edits are checked there).
