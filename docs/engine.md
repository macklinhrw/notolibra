# The browser engine

Web pages in Notolibra are drawn by **NotolibraEngine**, a Chromium build on `//content` with a small C API ([`ne_engine.h`](../native/crates/engine_sys/include/ne_engine.h)). It lives in its own repository, [notolibra-engine](https://github.com/macklinhrw/notolibra-engine), and is loaded by the app at run time with `dlopen` ([`engine_sys`](../native/crates/engine_sys)). The app builds and runs without it.

## Without the engine

Everything but web pages works. Package the app with:

```sh
cd native
cargo run -p bundle -- --no-engine
```

A browser pane then says the engine isn't installed, with the reason it couldn't be loaded. No prebuilt engine is published yet, so a browser needs the build below.

## Building the engine

It takes an Apple Silicon Mac, about 100 GB of free disk, and a few hours for the first build (later builds are incremental). You need Xcode, or the Command Line Tools with the engine's `clt.gn` args, plus Xcode 26's Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`), and Chromium's [depot_tools](https://commondatastorage.googleapis.com/chrome-infra-docs/flat/depot_tools/docs/html/depot_tools_tutorial.html#_setting_up) at `~/depot_tools`.

The engine repository sits inside a Chromium checkout at `src/notolibra`, the way Brave's `brave-core` sits at `src/brave`:

```sh
mkdir ~/chromium && cd ~/chromium
fetch --nohooks --no-history chromium      # makes ~/chromium/src
git clone https://github.com/macklinhrw/notolibra-engine src/notolibra
src/notolibra/scripts/sync                 # Chromium at the engine's CHROMIUM_VERSION, with its patches applied
src/notolibra/scripts/build --config release_test notolibra/engine
```

`scripts/build` refuses to start with less than 60 GiB free and stops itself if free memory runs low; re-running it resumes. The result is `NotolibraEngine.framework` and `libffmpeg.dylib` in `~/chromium/src/out/ReleaseTest`. The engine's [README](https://github.com/macklinhrw/notolibra-engine#readme) covers the build configurations, the patch series and how the engine works.

## Packaging the app with the engine

```sh
cd native
cargo run -p bundle                                   # uses ~/chromium/src/out/ReleaseTest
NOTOLIBRA_ENGINE_OUT=/path/to/out cargo run -p bundle # or an engine build elsewhere
```

The bundler copies the framework into the app and refuses a `ReleaseTest` build older than a `Dev` one, so a stale engine isn't packaged by accident. At run time the app looks for the framework at `NOTOLIBRA_ENGINE_FRAMEWORK`, then in its bundle's `Frameworks` folder, then at `~/chromium/src/out/Dev/NotolibraEngine.framework` (for runs straight from `target/`).

## Versions

- [`native/ENGINE_VERSION`](../native/ENGINE_VERSION) names the engine commit and Chromium version the app was last built against.
- `NE_API_VERSION` in `ne_engine.h` is checked when the app loads the engine, and every function the app uses must be present; otherwise the browser pane reports the engine as unavailable, with the reason.
- The app keeps its own copy of `ne_engine.h` in `native/crates/engine_sys/include/`; update it together with the engine.

## Licences

The engine's own code is GPL-3.0-or-later, as the app is. Chromium is BSD-3-Clause with its third-party components under their own licences, and FFmpeg (`libffmpeg.dylib`, built with a modified configuration) is LGPL-2.1-or-later. If you distribute an engine build, ship Chromium's credits (`tools/licenses/licenses.py credits`) and offer the FFmpeg source; see the engine README's Licences section.
