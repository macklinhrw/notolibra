//! `cargo run -p bundle [-- --release] [--out <dir>]`: package the prototype as
//! `bundle/notolibra-native.app` with the browser engine,
//! NotolibraEngine.framework, from an engine build (`NOTOLIBRA_ENGINE_OUT`,
//! default the newer of `~/chromium/src/out/ReleaseTest` and `out/Dev`). Build the app first
//! (`cargo build [--release]`).

use anyhow::Context as _;
use std::path::{Path, PathBuf};

const EXECUTABLE: &str = "notolibra-native";
const BUNDLE_ID: &str = "com.notolibra.native-prototype";
const DISPLAY_NAME: &str = "Notolibra Native";
const VERSION: &str = "0.1.0";

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let args: Vec<String> = std::env::args().collect();
        let release = args.iter().any(|arg| arg == "--release");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
        let target = root.join("target").join(if release { "release" } else { "debug" });
        // `--out <dir>` packages elsewhere, e.g. for test runs beside a copy in use.
        let output = args
            .iter()
            .position(|arg| arg == "--out")
            .and_then(|index| args.get(index + 1))
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("bundle"));
        let engine = engine_out()?;
        // Replace the bundle rather than overwriting files in it: macOS kills a
        // binary that was rewritten in place (its cached code signature no longer matches).
        let app = output.join(format!("{EXECUTABLE}.app"));
        if app.exists() {
            std::fs::remove_dir_all(&app)?;
        }
        let contents = app.join("Contents");
        for dir in ["MacOS", "Resources", "Frameworks"] {
            std::fs::create_dir_all(contents.join(dir))?;
        }
        let executable = target.join(EXECUTABLE);
        anyhow::ensure!(executable.exists(), "{} doesn't exist: build the app first", executable.display());
        std::fs::copy(&executable, contents.join("MacOS").join(EXECUTABLE))?;
        std::fs::write(contents.join("Info.plist"), info_plist())?;
        // The app icon, made by docs/brand/icon/make-icon.mjs.
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/AppIcon.icns"), contents.join("Resources/AppIcon.icns"))?;
        sign_for_jit(&app)?;
        package_engine(&app, &engine)?;
        println!("{}", app.display());
    }
    Ok(())
}

/// The app's Info.plist. `MallocNanoZone` stays off, as Chromium's apps
/// set it (PartitionAlloc); the usage descriptions are what pages can ask for.
fn info_plist() -> String {
    let usage = |key: &str, text: &str| format!("\t<key>{key}</key>\n\t<string>{text}</string>\n");
    let mut plist = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
        "<plist version=\"1.0\">\n<dict>\n"
    ));
    for (key, value) in [
        ("CFBundleName", EXECUTABLE),
        ("CFBundleIdentifier", BUNDLE_ID),
        ("CFBundleDisplayName", DISPLAY_NAME),
        ("CFBundleDevelopmentRegion", "English"),
        ("CFBundleVersion", VERSION),
        ("CFBundleShortVersionString", VERSION),
        ("CFBundleExecutable", EXECUTABLE),
        ("CFBundleIconFile", "AppIcon"),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleSignature", "????"),
        ("LSMinimumSystemVersion", "13.0"),
    ] {
        plist.push_str(&usage(key, value));
    }
    plist.push_str("\t<key>LSEnvironment</key>\n\t<dict>\n\t\t<key>MallocNanoZone</key>\n\t\t<string>0</string>\n\t</dict>\n");
    plist.push_str("\t<key>LSFileQuarantineEnabled</key>\n\t<true/>\n");
    plist.push_str("\t<key>NSSupportsAutomaticGraphicsSwitching</key>\n\t<true/>\n");
    for key in [
        "NSCameraUsageDescription",
        "NSMicrophoneUsageDescription",
        "NSBluetoothAlwaysUsageDescription",
        "NSLocationUsageDescription",
        "NSWebBrowserPublicKeyCredentialUsageDescription",
    ] {
        plist.push_str(&usage(key, "A web page in Notolibra asks for this."));
    }
    plist.push_str("</dict>\n</plist>\n");
    plist
}

/// Ad-hoc signs the app's executable with the one entitlement it needs:
/// `allow-jit`, without which JavaScriptCore (the PDF pane's PDF.js) runs
/// interpreted, five to eight times slower.
#[cfg(target_os = "macos")]
fn sign_for_jit(app: &Path) -> anyhow::Result<()> {
    let entitlements = std::env::temp_dir().join(format!("notolibra-entitlements-{}.plist", std::process::id()));
    std::fs::write(
        &entitlements,
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\"><dict><key>com.apple.security.cs.allow-jit</key><true/></dict></plist>\n"
        ),
    )?;
    let status = std::process::Command::new("codesign")
        .args(["--force", "--sign", "-", "--entitlements"])
        .arg(&entitlements)
        .arg(app.join("Contents/MacOS").join(EXECUTABLE))
        .status();
    let _ = std::fs::remove_file(&entitlements);
    anyhow::ensure!(status?.success(), "codesign failed");
    Ok(())
}

/// The engine build to package: `NOTOLIBRA_ENGINE_OUT`, else whichever of
/// `~/chromium/src/out/ReleaseTest` (optimized) and `out/Dev` holds the more
/// recently built framework, so a stale optimized build isn't packaged over
/// a newer development one.
fn engine_out() -> anyhow::Result<PathBuf> {
    let out = std::env::var_os("NOTOLIBRA_ENGINE_OUT").map(PathBuf::from).unwrap_or_else(|| {
        let src = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("chromium/src");
        let built = |dir: &PathBuf| std::fs::metadata(dir.join("NotolibraEngine.framework/NotolibraEngine")).and_then(|m| m.modified()).ok();
        [src.join("out/ReleaseTest"), src.join("out/Dev")]
            .into_iter()
            .filter_map(|dir| built(&dir).map(|time| (time, dir)))
            .max_by_key(|(time, _)| *time)
            .map(|(_, dir)| dir)
            .unwrap_or_else(|| src.join("out/Dev"))
    });
    anyhow::ensure!(
        out.join("NotolibraEngine.framework/NotolibraEngine").exists(),
        "no NotolibraEngine build in {}: build it in the engine repository (`scripts/build notolibra/engine`) or set NOTOLIBRA_ENGINE_OUT",
        out.display()
    );
    Ok(out)
}

/// Copies NotolibraEngine.framework (with its helper app inside) into the
/// app's Frameworks folder, where `engine_notolibra::framework_path` finds
/// it, with the shared libraries beside it in the engine's output folder:
/// Chromium's component libraries for a development (component) build,
/// FFmpeg's for every build. The framework finds them there
/// (`@loader_path/../../..`). Copies are APFS clones (`cp -c`), so they take
/// no disk space beside the build.
#[cfg(target_os = "macos")]
fn package_engine(app: &Path, out: &Path) -> anyhow::Result<()> {
    let frameworks = app.join("Contents/Frameworks");
    let framework = out.join("NotolibraEngine.framework");
    let status = std::process::Command::new("cp").arg("-cR").arg(&framework).arg(&frameworks).status()?;
    anyhow::ensure!(status.success(), "copying {} failed", framework.display());
    let mut libraries: Vec<PathBuf> = std::fs::read_dir(out)
        .with_context(|| format!("reading {}", out.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dylib") && path.is_file())
        .collect();
    libraries.sort();
    if !libraries.is_empty() {
        let status = std::process::Command::new("cp").arg("-c").args(&libraries).arg(&frameworks).status()?;
        anyhow::ensure!(status.success(), "copying the engine's shared libraries failed");
    }
    println!("packaged NotolibraEngine from {} ({} shared libraries)", out.display(), libraries.len());
    Ok(())
}
