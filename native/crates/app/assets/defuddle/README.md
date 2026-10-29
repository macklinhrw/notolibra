Defuddle 0.19.5, unmodified, for saving web pages as notes (`src/save_page.rs`; native/README.md, Saving web pages; docs/research/web-clipper/README.md for why). Copyright (c) 2025 Steph Ango (@kepano). Distributed under the MIT License in `LICENSE`.

- `defuddle.js`: the npm package's core browser bundle, `dist/index.js` (`defuddle@0.19.5`, https://registry.npmjs.org/defuddle/-/defuddle-0.19.5.tgz, SHA-256 1cbe156e923f38be0e3dc36bb22d1e20d708349b17fd26bb8136b221451f4ae4, integrity sha512-WpgFv5TWA8s8bWRXMb+tosdEbdeZwgrKYw+BQiuTQfQc4XdCm69Yq/76Lzgvr0ALC1VxZcMWwjNGGgIstcxUtw==). It has no dependencies. The package's `LICENSE` is the file here.

SHA-256 of the files as vendored:

```
9111f51a2ba7289c0586d00b04234af46fb23dab5db7ad3b837b615ed8d2f922  defuddle.js
c63e6774d9c9da3de01428e0809080c4758de3636c8e9e6fe51525c9ab4cd092  LICENSE
```

To update: fetch the new version's tarball with `npm pack defuddle@<version> --ignore-scripts` into an empty scratch folder, check the licence, replace these files, update the hashes here and `DEFUDDLE_VERSION` in `src/save_page.rs`, and run the hidden `NOTOLIBRA_BROWSING_TEST=1` check (its Save page step) and `NOTOLIBRA_SAVE_PAGES` over real pages (native/README.md, Saving web pages). `assets/save_page/page.js` loads it and decides when its reading is used.
