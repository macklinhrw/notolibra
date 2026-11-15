//! Timings on a vault (read only; the cache goes in a temporary folder):
//!
//! ```sh
//! python3 archive/electron/scripts/native-editor/index-vault.py /tmp/nl-index-20k 20000
//! VAULT_INDEX_VAULT=/tmp/nl-index-20k cargo test -p vault_index --test timings -- --ignored --nocapture
//! ```

use note_model::search::SearchOptions;
use std::time::{Duration, Instant};
use vault_index::{Options, VaultIndex};

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().unwrap_or(0.) / 1024.
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn time<T>(runs: usize, mut f: impl FnMut() -> T) -> (f64, T) {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let started = Instant::now();
        last = Some(f());
        times.push(started.elapsed().as_secs_f64() * 1000.);
    }
    (median(times), last.unwrap())
}

/// The note pane's tag catalog before the vault index (a copy of
/// `note_pane.rs` as of October 18, 2026): every note read and its tags
/// parsed, on every note open and save.
mod before {
    #![allow(dead_code)]
    use note_model::frontmatter::inspect_frontmatter;
    use std::path::Path;

    pub fn page_options(root: &Path, from: Option<&str>) -> (Vec<note_model::tags::TagOption>, note_model::completion::CompletionRanking) {
        use note_model::rename::{PageResolver, page_aliases, page_link};
        use note_model::tags::TagOption;
        let catalog = vault_catalog(root);
        let notes: Vec<(String, Vec<String>)> = catalog.notes.iter().map(|(path, content)| (path.clone(), page_aliases(content))).collect();
        let resolver = PageResolver::new(&root.to_string_lossy(), &notes, &catalog.folders, &catalog.files);
        let title = |path: &str| name_stem(path).to_owned();
        let mut titles: std::collections::HashMap<String, usize> = Default::default();
        for (path, _) in &notes {
            *titles.entry(title(path).to_lowercase()).or_default() += 1;
        }
        let mut order: Vec<String> = Vec::new();
        let mut options: std::collections::HashMap<String, TagOption> = Default::default();
        for (path, aliases) in &notes {
            let name = title(path);
            let target = if titles[&name.to_lowercase()] == 1 { name.clone() } else { format!("/{}", path.trim_end_matches(".md")) };
            order.push(path.clone());
            options.insert(
                path.clone(),
                TagOption { name, path: Some(path.clone()), aliases: aliases.clone(), target: Some(target), count: 0, persisted: true },
            );
        }
        for (path, content) in &catalog.notes {
            let mut used = std::collections::HashSet::new();
            for name in extract_tags(content) {
                let key = resolver.resolve(path, &page_link(&name)).unwrap_or_else(|| format!("missing:{}", name.to_lowercase()));
                if !used.insert(key.clone()) {
                    continue;
                }
                match options.get_mut(&key) {
                    Some(option) => {
                        option.count += 1;
                        if option.path.is_some() && !option.aliases.contains(&name) {
                            option.aliases.push(name);
                        }
                    }
                    None => {
                        order.push(key.clone());
                        options.insert(
                            key,
                            TagOption { name: name.clone(), target: Some(name), count: 1, persisted: true, ..Default::default() },
                        );
                    }
                }
            }
        }
        let mut ranking = note_model::completion::CompletionRanking::default();
        ranking.open.extend(from.map(str::to_owned));
        for (path, _) in &notes {
            let created = std::fs::metadata(root.join(path))
                .and_then(|meta| meta.created())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0., |since| since.as_secs_f64() * 1000.);
            std::sync::Arc::make_mut(&mut ranking.created).insert(path.clone(), created);
        }
        let tags = order
            .into_iter()
            .filter_map(|key| options.remove(&key))
            .map(|mut option| {
                if let (Some(from), Some(path)) = (from, option.path.clone()) {
                    let short = resolver.resolve(from, &page_link(&option.name)).as_deref() == Some(path.as_str());
                    option.target = Some(if short { option.name.clone() } else { format!("/{}", path.trim_end_matches(".md")) });
                }
                option
            })
            .collect();
        (tags, ranking)
    }

    /// `extractTags(content)` (`src/notes/tags.ts`): a note's tags, from its
    /// `tags` property and inline, each once.
    fn extract_tags(content: &str) -> Vec<String> {
        use note_model::frontmatter::PropertyValue;
        if !content.contains('#') && !content.split('\n').any(|line| line.starts_with("tags:")) {
            return Vec::new();
        }
        let mut result: Vec<(String, String)> = Vec::new();
        let mut add = |value: &str| {
            if let Some(tag) = note_model::tags::clean_tag(value)
                && !result.iter().any(|(key, _)| *key == tag.to_lowercase())
            {
                result.push((tag.to_lowercase(), tag));
            }
        };
        let header = inspect_frontmatter(content);
        if let Some(tags) = header.properties().iter().find(|p| p.name == "tags") {
            match &tags.value {
                PropertyValue::List(values) => values.iter().for_each(|value| add(value)),
                PropertyValue::Text(value) => add(value),
                _ => {}
            }
        }
        if content.contains('#') {
            let tree = markdown::parse(content);
            for tag in note_model::tags::inline_tags(content, &tree) {
                add(&tag.name);
            }
        }
        result.into_iter().map(|(_, tag)| tag).collect()
    }

    /// A file name without its extension.
    fn name_stem(path: &str) -> &str {
        let name = path.rsplit('/').next().unwrap_or(path);
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }

    /// Every visible file and folder of the vault (vault-relative, `/`), and
    /// each note's text.
    struct VaultCatalog {
        files: Vec<String>,
        folders: Vec<String>,
        notes: std::collections::BTreeMap<String, String>,
    }

    fn vault_catalog(root: &Path) -> VaultCatalog {
        let mut catalog = VaultCatalog { files: Vec::new(), folders: Vec::new(), notes: Default::default() };
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name == "node_modules" {
                    continue;
                }
                let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    catalog.folders.push(relative);
                    stack.push(path);
                } else if kind.is_file() {
                    if name.to_lowercase().ends_with(".md")
                        && let Ok(text) = std::fs::read_to_string(&path)
                    {
                        catalog.notes.insert(relative.clone(), text);
                    }
                    catalog.files.push(relative);
                }
            }
        }
        catalog
    }
}

#[test]
#[ignore]
fn timings() {
    let _ = env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
    let Some(vault) = std::env::var_os("VAULT_INDEX_VAULT").map(std::path::PathBuf::from) else { return };
    let vault = vault.canonicalize().unwrap();
    let support = std::env::temp_dir().join(format!("vault-index-timings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&support);
    let before = rss_mb();
    let options = || Options { support: Some(support.clone()), watch: false, threads: 0 };
    let index = VaultIndex::open(&vault, options());
    assert!(index.wait_ready(Duration::from_secs(600)));
    let cold = index.stats();
    eprintln!(
        "cold: {} notes, {} files, {:.0} ms (cache {:.0}, walk {:.0}, read+analyse {:.0}, index {:.0}, write {:.0}); RSS +{:.0} MB",
        cold.notes,
        cold.files,
        cold.first_scan_ms,
        cold.scan_parts_ms[0],
        cold.scan_parts_ms[1],
        cold.scan_parts_ms[2],
        cold.scan_parts_ms[3],
        cold.scan_parts_ms[4],
        rss_mb() - before
    );
    // Queries.
    let target = index.records().iter().max_by_key(|n| index.linked(&n.path).0.len()).map(|n| n.path.clone()).unwrap();
    let (ms, (groups, _)) = time(20, || index.linked(&target));
    eprintln!("linked {target}: {} groups, median {ms:.2} ms", groups.len());
    let names = index.names(&target);
    let (ms, unlinked) = time(5, || index.unlinked(&target, &names, &[]));
    eprintln!("unlinked {target} {names:?}: {} groups, median {ms:.1} ms", unlinked.len());
    for name in ["Note 00007", "Shared 7"] {
        let path = index.records().iter().find(|n| n.title == name).map(|n| n.path.clone());
        if let Some(path) = path {
            let names = index.names(&path);
            let (ms, found) = time(5, || index.unlinked(&path, &names, &[]));
            eprintln!("unlinked {path}: {} groups, median {ms:.1} ms", found.len());
        }
    }
    for query in ["river", "lantern copper", "kernel vertex proof", "zzzz", "Note 00042"] {
        let (ms, results) = time(10, || index.search(query, &SearchOptions::default()));
        eprintln!("search {query:?}: {} pages, {} blocks, median {ms:.1} ms", results.page_count, results.block_count);
    }
    let (ms, snapshot) = time(5, || index.blocks());
    eprintln!("blocks snapshot (cached after the first): median {ms:.2} ms, {} pages", snapshot.pages.len());
    let (ms, hits) = time(10, || snapshot.search(None, "quiet stone", None, 60));
    eprintln!("block search: {} hits, median {ms:.2} ms", hits.len());
    let from = index.records()[0].path.clone();
    let (ms, (tags, _)) = time(5, || index.page_options(Some(&from)));
    eprintln!("page options: {} options, median {ms:.1} ms", tags.len());
    let (ms, (old, _)) = time(1, || before::page_options(&vault, Some(&from)));
    eprintln!("page options before the index (every note read, per note open): {} options, {ms:.0} ms", old.len());
    let moves = std::collections::HashMap::from([(from.clone(), "Renamed.md".to_owned())]);
    let (ms, candidates) = time(5, || index.rename_candidates(&moves));
    eprintln!("rename candidates from link targets: {} notes to read, median {ms:.1} ms", candidates.map_or(0, |c| c.len()));
    let (ms, link) = time(50, || index.link(&from, "brain-note:Note%2000042"));
    eprintln!("link: {:?}, median {:.3} ms", link.map(|d| d.vault_path().map(str::to_owned)), ms);
    let (ms, graph) = time(3, || index.graph_catalog());
    eprintln!("graph catalog: {} notes, median {ms:.1} ms", graph.notes.len());
    let rss = rss_mb();
    index.shutdown();
    drop(index);
    eprintln!("RSS with the index: {rss:.0} MB");
    // Warm: from the cache.
    let index = VaultIndex::open(&vault, options());
    assert!(index.wait_ready(Duration::from_secs(600)));
    let warm = index.stats();
    eprintln!(
        "warm: {} notes ({} cached, {} read) in {:.0} ms (cache read+decode {:.0}, walk {:.0}, read {:.0}, index {:.0}, write {:.0})",
        warm.notes,
        warm.cached,
        warm.reads,
        warm.first_scan_ms,
        warm.scan_parts_ms[0],
        warm.scan_parts_ms[1],
        warm.scan_parts_ms[2],
        warm.scan_parts_ms[3],
        warm.scan_parts_ms[4]
    );
    let started = Instant::now();
    index.rescan();
    index.flush();
    eprintln!("rescan with nothing changed: {:.0} ms, {} reads", started.elapsed().as_secs_f64() * 1000., index.stats().reads);
    index.shutdown();
    let size = std::fs::read_dir(support.join("knowledge")).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum::<u64>();
    eprintln!("cache on disk: {:.1} MB", size as f64 / 1e6);
    let _ = std::fs::remove_dir_all(&support);
}

/// One change at a time, timed from the index hearing of it to the change
/// applied (`touched` and `flush`, no watcher). Writes to the vault: scratch
/// vaults under the temporary folder only.
///
/// ```sh
/// VAULT_INDEX_VAULT=/tmp/nl-index-50k cargo test -p vault_index --test timings changes -- --ignored --nocapture
/// ```
#[test]
#[ignore]
fn changes() {
    let _ = env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
    let Some(vault) = std::env::var_os("VAULT_INDEX_VAULT").map(std::path::PathBuf::from) else { return };
    let vault = vault.canonicalize().unwrap();
    assert!(vault.starts_with("/private/tmp") || vault.starts_with(std::env::temp_dir().canonicalize().unwrap()), "scratch vaults only");
    let index = VaultIndex::open(&vault, Options { support: None, watch: false, threads: 0 });
    assert!(index.wait_ready(Duration::from_secs(600)));
    let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.;
    let step = |name: &str, paths: Vec<String>, work: &dyn Fn()| {
        work();
        let started = Instant::now();
        index.touched(paths);
        index.flush();
        eprintln!("{name}: {:.1} ms", ms(started));
    };
    let notes = index.note_paths();
    let one = notes[notes.len() / 2].clone();
    let text = std::fs::read_to_string(vault.join(&one)).unwrap();
    let target = vault_index::catalog::title_of(&notes[7]);
    for round in 0..2 {
        eprintln!("-- round {round}");
        step("prose edit", vec![one.clone()], &|| {
            std::fs::write(vault.join(&one), format!("{text}\nMore prose, round {round}.\n")).unwrap()
        });
        step("a new link", vec![one.clone()], &|| {
            std::fs::write(vault.join(&one), format!("{text}\nNow linking [[{target}]].\n")).unwrap()
        });
        step("a new note", vec!["Added note.md".into()], &|| {
            std::fs::write(vault.join("Added note.md"), "# Added\n\n[[Target]]\n").unwrap()
        });
        step("an alias added", vec!["Added note.md".into()], &|| {
            std::fs::write(vault.join("Added note.md"), "---\naliases: [Note 00011]\n---\n# Added\n").unwrap()
        });
        step("a note deleted", vec!["Added note.md".into()], &|| std::fs::remove_file(vault.join("Added note.md")).unwrap());
        let renamed = format!("{}/Renamed one.md", vault_index::catalog::parent_of(&one));
        step("a note renamed", vec![one.clone(), renamed.clone()], &|| std::fs::rename(vault.join(&one), vault.join(&renamed)).unwrap());
        step("renamed back", vec![one.clone(), renamed.clone()], &|| std::fs::rename(vault.join(&renamed), vault.join(&one)).unwrap());
        std::fs::write(vault.join(&one), &text).unwrap();
        index.touched([one.clone()]);
        index.flush();
    }
    // A folder of 1,000 notes moved, and back.
    let folder = "Area 03";
    let count = index.catalog().below(folder).filter(|e| e.is_note()).count();
    step(&format!("a folder of {count} notes moved"), vec![folder.into(), "Moved folder".into()], &|| {
        std::fs::rename(vault.join(folder), vault.join("Moved folder")).unwrap()
    });
    step("moved back", vec![folder.into(), "Moved folder".into()], &|| {
        std::fs::rename(vault.join("Moved folder"), vault.join(folder)).unwrap()
    });
    // A checkout touching 5,000 notes (a line added to each), then reverted.
    let many: Vec<String> = notes.iter().step_by((notes.len() / 5000).max(1)).take(5000).cloned().collect();
    let saved: Vec<(String, String)> = many.iter().map(|p| (p.clone(), std::fs::read_to_string(vault.join(p)).unwrap())).collect();
    step(&format!("{} notes rewritten", many.len()), many.clone(), &|| {
        for (path, text) in &saved {
            std::fs::write(vault.join(path), format!("{text}\nCheckout line [[{target}]].\n")).unwrap();
        }
    });
    step("reverted", many.clone(), &|| {
        for (path, text) in &saved {
            std::fs::write(vault.join(path), text).unwrap();
        }
    });
    index.shutdown();
}
