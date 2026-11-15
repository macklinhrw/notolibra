//! `cargo run -p bundle [-- --release] [--out <dir>] [--no-engine]`: package the app as
//! `bundle/notolibra-native.app` with the browser engine,
//! NotolibraEngine.framework, from an engine build (`NOTOLIBRA_ENGINE_OUT`,
//! default `~/chromium/src/out/ReleaseTest`, refused if older than `out/Dev`). Build the app first
//! (`cargo build [--release]`).

use anyhow::Context as _;
use std::path::{Path, PathBuf};

const EXECUTABLE: &str = "notolibra-native";
const BUNDLE_ID: &str = "com.notolibra.app";
const DISPLAY_NAME: &str = "Notolibra";
const VERSION: &str = "0.1.0";

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let args: Vec<String> = std::env::args().collect();
        let release = args.iter().any(|arg| arg == "--release");
        // `--no-engine`: the app without NotolibraEngine (the browser applet's
        // Chromium), as a base app the engine would be downloaded into later
        // (docs/cross-platform-core.md, Core applets and extensions). Browser
        // panes are then empty and the log says why.
        let with_engine = !args.iter().any(|arg| arg == "--no-engine");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
        let target = root.join("target").join(if release { "release" } else { "debug" });
        // `--out <dir>` packages elsewhere, e.g. for test runs beside a copy in use.
        let output = args
            .iter()
            .position(|arg| arg == "--out")
            .and_then(|index| args.get(index + 1))
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("bundle"));
        let engine = if with_engine { Some(engine_out()?) } else { None };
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
        package_language_servers(&root, &contents)?;
        package_verovio(&root, &contents)?;
        match &engine {
            Some(engine) => package_engine(&app, engine)?,
            None => println!("packaged without NotolibraEngine (--no-engine)"),
        }
        sign(&app)?;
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

/// Signs the app, last, so its seal covers the engine copied in, with the
/// one entitlement it needs: `allow-jit`, without which JavaScriptCore (the
/// PDF pane's PDF.js) runs interpreted, five to eight times slower.
///
/// The signature comes from a fixed local identity ([`local_identity`]), so
/// macOS's privacy settings (Files and Folders, Accessibility, the camera…)
/// know each new build as the same app. Until October 25, 2026 the bundle was
/// signed ad hoc, which names an app by its binary's hash: every rebuild was
/// a new app to them and lost its permissions. `NOTOLIBRA_SIGN_IDENTITY`
/// picks another identity (a certificate's name or SHA-1), `-` signs ad hoc.
#[cfg(target_os = "macos")]
fn sign(app: &Path) -> anyhow::Result<()> {
    let identity = match std::env::var("NOTOLIBRA_SIGN_IDENTITY") {
        Ok(identity) => identity,
        Err(_) => local_identity().context("setting up the local signing identity (NOTOLIBRA_SIGN_IDENTITY=- signs ad hoc)")?,
    };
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
        .args(["--force", "--sign", &identity, "--entitlements"])
        .arg(&entitlements)
        .arg(app)
        .status();
    let _ = std::fs::remove_file(&entitlements);
    anyhow::ensure!(status?.success(), "codesign failed");
    let status = std::process::Command::new("codesign").args(["--verify", "--strict"]).arg(app).status()?;
    anyhow::ensure!(status.success(), "the signed app doesn't verify");
    Ok(())
}

/// The name of the local signing certificate.
const LOCAL_IDENTITY: &str = "Notolibra Local Code Signing";

/// The SHA-1 of the local signing identity, made the first time: a
/// self-signed code signing certificate in a keychain of its own
/// (`~/Library/Application Support/Notolibra/signing`; until the public
/// release `…/Notolibra Native Prototype/signing`, moved here once),
/// whose random password sits beside it, so signing never asks for one or
/// shows a dialog. Nothing has to trust the certificate: macOS only
/// compares later builds' signatures with it. codesign finds identities only
/// in the keychain search list, so the keychain joins it.
#[cfg(target_os = "macos")]
fn local_identity() -> anyhow::Result<String> {
    let home = PathBuf::from(std::env::var_os("HOME").context("no HOME")?);
    let (old, support) =
        (home.join("Library/Application Support/Notolibra Native Prototype"), home.join("Library/Application Support/Notolibra"));
    if old.is_dir() && !support.exists() {
        std::fs::rename(&old, &support).with_context(|| format!("moving {} to {}", old.display(), support.display()))?;
    }
    let dir = support.join("signing");
    let keychain = dir.join("notolibra-signing.keychain-db");
    let password_file = dir.join("keychain-password");
    let keychain_arg = keychain.to_string_lossy().into_owned();
    if !keychain.exists() {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        std::fs::create_dir_all(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        let mut bytes = [0u8; 24];
        std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
        let password: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        std::io::Write::write_all(
            &mut std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&password_file)?,
            password.as_bytes(),
        )?;
        // The system's LibreSSL: OpenSSL 3 and later write PKCS #12 files
        // the keychain can't import.
        let config = dir.join("certificate.cnf");
        std::fs::write(
            &config,
            format!(
                "[req]\ndistinguished_name = dn\nx509_extensions = ext\nprompt = no\n[dn]\nCN = {LOCAL_IDENTITY}\n[ext]\nbasicConstraints = critical,CA:false\nkeyUsage = critical,digitalSignature\nextendedKeyUsage = critical,codeSigning\n"
            ),
        )?;
        let (key, certificate, bundle) = (dir.join("key.pem"), dir.join("certificate.pem"), dir.join("identity.p12"));
        let made = (|| -> anyhow::Result<()> {
            run(
                "/usr/bin/openssl",
                &[
                    "req",
                    "-x509",
                    "-newkey",
                    "rsa:2048",
                    "-nodes",
                    "-days",
                    "36500",
                    "-config",
                    &arg(&config),
                    "-keyout",
                    &arg(&key),
                    "-out",
                    &arg(&certificate),
                ],
            )?;
            let pass = format!("pass:{password}");
            run(
                "/usr/bin/openssl",
                &[
                    "pkcs12",
                    "-export",
                    "-inkey",
                    &arg(&key),
                    "-in",
                    &arg(&certificate),
                    "-name",
                    LOCAL_IDENTITY,
                    "-passout",
                    &pass,
                    "-out",
                    &arg(&bundle),
                ],
            )?;
            run("security", &["create-keychain", "-p", &password, &keychain_arg])?;
            // No automatic locking; signing unlocks it anyway.
            run("security", &["set-keychain-settings", &keychain_arg])?;
            run("security", &["unlock-keychain", "-p", &password, &keychain_arg])?;
            run("security", &["import", &arg(&bundle), "-k", &keychain_arg, "-P", &password, "-T", "/usr/bin/codesign"])?;
            run("security", &["set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", &password, &keychain_arg])?;
            Ok(())
        })();
        for file in [&config, &key, &certificate, &bundle] {
            let _ = std::fs::remove_file(file);
        }
        if let Err(error) = made {
            let _ = std::process::Command::new("security").args(["delete-keychain", &keychain_arg]).status();
            let _ = std::fs::remove_file(&keychain);
            return Err(error);
        }
        println!("made the signing identity \"{LOCAL_IDENTITY}\" in {}", keychain.display());
    }
    let password = std::fs::read_to_string(&password_file).with_context(|| format!("reading {}", password_file.display()))?;
    run("security", &["unlock-keychain", "-p", password.trim(), &keychain_arg])?;
    let listed = run("security", &["list-keychains", "-d", "user"])?;
    let mut search: Vec<String> =
        listed.lines().map(|line| line.trim().trim_matches('"').to_owned()).filter(|line| !line.is_empty()).collect();
    if !search.iter().any(|path| Path::new(path) == keychain) {
        search.push(keychain_arg.clone());
        let mut args = vec!["list-keychains", "-d", "user", "-s"];
        args.extend(search.iter().map(String::as_str));
        run("security", &args)?;
    }
    let identities = run("security", &["find-identity", "-p", "codesigning", &keychain_arg])?;
    identities
        .lines()
        .find(|line| line.contains(&format!("\"{LOCAL_IDENTITY}\"")))
        .and_then(|line| line.split_whitespace().nth(1))
        .map(str::to_owned)
        .with_context(|| format!("no \"{LOCAL_IDENTITY}\" in {}", keychain.display()))
}

#[cfg(target_os = "macos")]
fn arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Runs a command, returning its output, or its error output as the error.
#[cfg(target_os = "macos")]
fn run(program: &str, args: &[&str]) -> anyhow::Result<String> {
    let output = std::process::Command::new(program).args(args).output().with_context(|| format!("running {program}"))?;
    anyhow::ensure!(
        output.status.success(),
        "{program} {} failed: {}",
        args.first().unwrap_or(&""),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The engine build to package: `NOTOLIBRA_ENGINE_OUT`, else the optimized
/// `~/chromium/src/out/ReleaseTest`, never the development build on its own
/// accord. `out/Dev` has DCHECKs on, and a failed one stops the page's
/// renderer ("This page crashed") where Chrome carries on: in October 2026
/// a newer `out/Dev` was packaged over a stale ReleaseTest for days, and
/// delta.dev, dpm.lol, Reddit and a streamed video crashed on debug-only
/// checks.
/// A ReleaseTest older than `out/Dev`'s engine is refused rather than
/// packaged, so recent engine changes aren't silently left out.
fn engine_out() -> anyhow::Result<PathBuf> {
    if let Some(out) = std::env::var_os("NOTOLIBRA_ENGINE_OUT").map(PathBuf::from) {
        anyhow::ensure!(out.join("NotolibraEngine.framework/NotolibraEngine").exists(), "no NotolibraEngine build in {}", out.display());
        return Ok(out);
    }
    let src = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("chromium/src");
    let (release, dev) = (src.join("out/ReleaseTest"), src.join("out/Dev"));
    let build = "`scripts/build --config release_test notolibra/engine` in the engine repository";
    let dev_choice = format!(
        "set NOTOLIBRA_ENGINE_OUT to a prebuilt engine's folder or to {} (the development engine, DCHECKs and all), or package without the browser engine with `cargo run -p bundle -- --no-engine`",
        dev.display()
    );
    let Some(release_built) = modified(&release.join("NotolibraEngine.framework/NotolibraEngine")) else {
        anyhow::bail!("no optimized engine build in {}: build it with {build}, {dev_choice}", release.display());
    };
    // A development build is a component build: a Blink or V8 change relinks
    // their libraries, not the framework, so its newest library counts too.
    let dev_built = std::fs::read_dir(&dev)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dylib"))
        .chain([dev.join("NotolibraEngine.framework/NotolibraEngine")])
        .filter_map(|path| modified(&path).map(|time| (time, path)))
        .max_by_key(|(time, _)| *time);
    if let Some((dev_time, newest)) = dev_built {
        anyhow::ensure!(
            dev_time <= release_built,
            "{} is older than the development engine ({} was built after it): rebuild it with {build} (minutes when only a few files changed), {dev_choice}",
            release.display(),
            newest.display()
        );
    }
    Ok(release)
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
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

/// Copies Verovio (docs/sheet-music.md), built by scripts/build-verovio.sh,
/// into the app: `libverovio.dylib` into `Contents/Frameworks`, where the
/// `score` crate loads it at run time (it stays its own library, as its
/// LGPL licence asks), and its fonts into `Contents/Resources/verovio`. Not
/// built, the app is packaged without it and shows music as code.
#[cfg(target_os = "macos")]
fn package_verovio(root: &Path, contents: &Path) -> anyhow::Result<()> {
    let vendor = root.join("vendor/verovio");
    let library = vendor.join("lib/aarch64-apple-darwin/libverovio.dylib");
    if !library.is_file() {
        println!("warning: {} isn't built (scripts/build-verovio.sh); packaging without sheet music", library.display());
        return Ok(());
    }
    let status = std::process::Command::new("cp").arg("-c").arg(&library).arg(contents.join("Frameworks")).status()?;
    anyhow::ensure!(status.success(), "copying {} failed", library.display());
    let target = contents.join("Resources/verovio");
    let status = std::process::Command::new("cp").arg("-cR").arg(vendor.join("data")).arg(&target).status()?;
    anyhow::ensure!(status.success(), "copying Verovio's resources failed");
    Ok(())
}

/// Copies the Code applet's TypeScript and Pyright (`language-servers`,
/// pinned in its package.json and package-lock.json) into
/// `Contents/Resources/language-servers`, as APFS clones. Their
/// `node_modules` is installed with `npm ci` when missing or older than the
/// lock file; without npm the app is packaged without them, and the Code
/// applet falls back to servers on the PATH.
#[cfg(target_os = "macos")]
fn package_language_servers(root: &Path, contents: &Path) -> anyhow::Result<()> {
    let servers = root.join("language-servers");
    let modules = servers.join("node_modules");
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let stale = match (modified(&modules.join(".package-lock.json")), modified(&servers.join("package-lock.json"))) {
        (Some(installed), Some(locked)) => installed < locked,
        _ => true,
    };
    if stale {
        println!("installing the language servers (npm ci in {})", servers.display());
        let installed = std::process::Command::new("npm").args(["ci", "--no-audit", "--no-fund"]).current_dir(&servers).status();
        if !installed.is_ok_and(|status| status.success()) {
            println!("warning: npm ci failed in {}; packaging without TypeScript and Pyright", servers.display());
            return Ok(());
        }
    }
    let target = contents.join("Resources/language-servers");
    std::fs::create_dir_all(&target)?;
    std::fs::copy(servers.join("package.json"), target.join("package.json"))?;
    let status = std::process::Command::new("cp").arg("-cR").arg(&modules).arg(&target).status()?;
    anyhow::ensure!(status.success(), "copying {} failed", modules.display());
    Ok(())
}
