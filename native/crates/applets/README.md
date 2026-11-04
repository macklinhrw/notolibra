# Applets

One crate per applet of the native app, split out of the app crate in November 2026 so each builds and tests on its own (native/README.md → Crates). They depend on `app_core` (the shared foundation and the host interface, `app_core::host`) and on lower crates, never on the app crate, which composes them.
