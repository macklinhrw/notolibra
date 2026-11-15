//! Sync with Macklin Life's hub: the requests and token store of
//! `electron/task-data.ts`, and the steps of `src/tasks/sync/client.ts`'s
//! run. Off unless turned on in Settings → Tasks. Requests are made off the
//! interface thread by the app; the steps that touch notes run on it.
//!
//! A run: notice local edits ([`crate::engine::observe_local`]); send the
//! outbox ([`push`]); pull the change log from the cursor ([`pull`]); plan
//! the merge ([`crate::engine::plan_sync`]); write the hub's rows into the
//! notes ([`write_rows`]); keep changes made meanwhile
//! ([`crate::engine::rebase`]); send what the hub lacks.

use crate::actions::{Actions, Notes, TaskStore};
use crate::document::{Placement, TaskRef};
use crate::engine::{Change, line_patch, new_task_of, path_of, wire_change};
use crate::index::TaskIndex;
use crate::ledger::Outgoing;
use crate::rows::{Row, str_field};
use note_model::js_date::Zone;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PULL_EVERY: Duration = Duration::from_secs(120);
pub const SEND_AFTER: Duration = Duration::from_secs(8);
pub const OBSERVE_AFTER: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(20);

/// The first 16 hex digits of the vault path's SHA-256 (`hash`), naming
/// each vault's data file and token.
pub fn vault_hash(vault: &str) -> String {
    let digest = Sha256::digest(vault.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A route on the hub.
pub trait Transport {
    fn call(&self, route: &str, body: &Value) -> Result<Value, String>;
}

/// `TaskDataService.request`'s checks: https, except on localhost; routes
/// after any path the address has.
pub fn endpoint(base: &str, route: &str) -> Result<String, String> {
    let uri: ureq::http::Uri = base.trim().parse().map_err(|_| "The sync server address isn’t a valid URL.".to_owned())?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err("The sync server address isn’t a valid URL.".into());
    };
    let host = authority.host();
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1");
    if scheme != "https" && !(scheme == "http" && local) {
        return Err("The sync server must use https.".into());
    }
    Ok(format!("{scheme}://{authority}{}{route}", uri.path().trim_end_matches('/')))
}

/// Requests over HTTP with the hub's token.
pub struct HttpTransport {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl HttpTransport {
    pub fn new(base: &str, token: &str) -> Result<HttpTransport, String> {
        endpoint(base, "/sync/pull")?;
        let agent = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build().into();
        Ok(HttpTransport { base: base.trim().to_owned(), token: token.to_owned(), agent })
    }
}

impl Transport for HttpTransport {
    fn call(&self, route: &str, body: &Value) -> Result<Value, String> {
        let url = endpoint(&self.base, route)?;
        let response = self
            .agent
            .post(&url)
            .header("content-type", "application/json")
            .header("authorization", &format!("Bearer {}", self.token))
            .send(body.to_string().as_bytes());
        let mut response = match response {
            Ok(response) => response,
            Err(ureq::Error::Timeout(_)) => return Err("The sync server didn’t answer in time.".into()),
            Err(error) => return Err(format!("The sync server couldn’t be reached ({error}).")),
        };
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        if status == 401 {
            return Err("The sync server refused the token.".into());
        }
        if !(200..300).contains(&status) {
            let detail: String = text.chars().take(200).collect();
            return Err(format!(
                "The sync server answered {status}{}.",
                if detail.is_empty() { String::new() } else { format!(": {detail}") }
            ));
        }
        serde_json::from_str(&text).map_err(|error| format!("The sync server's answer isn't JSON ({error})."))
    }
}

/// Sends `outbox`, oldest first, 500 at a time; the sequence acknowledged.
pub fn push(transport: &dyn Transport, client_id: &str, outbox: &[Outgoing]) -> Result<Option<i64>, String> {
    let mut through = None;
    for batch in outbox.chunks(500).take(200) {
        let changes: Vec<Value> = batch.iter().map(wire_change).collect();
        let result = transport.call("/sync/push", &json!({ "clientId": client_id, "changes": changes }))?;
        let acknowledged =
            result.get("acknowledgedThrough").and_then(Value::as_f64).map(|v| v as i64).unwrap_or(batch.last().map_or(0, |c| c.sequence));
        through = Some(acknowledged);
    }
    Ok(through)
}

/// Pulls the change log from `cursor`, 500 at a time; the changes and the new cursor.
pub fn pull(transport: &dyn Transport, cursor: Option<&str>) -> Result<(Vec<Change>, Option<String>), String> {
    let mut pulled = Vec::new();
    let mut cursor = cursor.map(str::to_owned);
    for _ in 0..400 {
        let result = transport.call("/sync/pull", &json!({ "cursor": cursor, "limit": 500 }))?;
        if let Some(changes) = result.get("changes").and_then(Value::as_array) {
            pulled.extend(changes.iter().filter_map(Change::from_json));
        }
        cursor = match result.get("cursor") {
            Some(Value::String(next)) => Some(next.clone()),
            Some(Value::Number(next)) => Some(next.to_string()),
            _ => cursor,
        };
        if !result.get("hasMore").and_then(Value::as_bool).unwrap_or(false) {
            break;
        }
    }
    Ok((pulled, cursor))
}

/// Drops acknowledged changes from the outbox.
pub fn acknowledge(store: &mut TaskStore, through: i64) {
    store.update(|data| {
        let mut next = data.clone();
        next.sync.outbox.retain(|c| c.sequence > through);
        next
    });
}

/// `write`: synced rows into the task notes, parents before their
/// sub-tasks, in the hub's order: new tasks, edits, moves and deletions.
/// The phone's changes aren't steps to undo here.
pub fn write_rows(
    store: &mut TaskStore,
    notes: &mut dyn Notes,
    index: &TaskIndex,
    rows: &[Row],
    today: &str,
    zone: Zone,
) -> Result<(), String> {
    let depth = |row: &Row| {
        let mut depth = 0;
        let mut seen = std::collections::HashSet::new();
        let mut current = row.clone();
        while let Some(parent) = str_field(&current, "parent_id").and_then(|id| rows.iter().find(|r| str_field(r, "id") == Some(id))) {
            if !seen.insert(str_field(parent, "id").unwrap_or_default().to_owned()) {
                break;
            }
            depth += 1;
            current = parent.clone();
        }
        depth
    };
    let mut ordered: Vec<&Row> = rows.iter().collect();
    ordered.sort_by(|a, b| {
        let position = |r: &Row| r.get("position").and_then(Value::as_f64).unwrap_or(0.);
        depth(a)
            .cmp(&depth(b))
            .then(position(a).partial_cmp(&position(b)).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| str_field(a, "time").unwrap_or("99").cmp(str_field(b, "time").unwrap_or("99")))
    });
    let mut actions = Actions { store, notes, today: today.to_owned(), history: false };
    for row in ordered {
        let Some(id) = str_field(row, "id") else { continue };
        let path = path_of(index, str_field(row, "project"));
        let deleted = row.get("deleted_at").is_some_and(|v| !v.is_null());
        let parent = str_field(row, "parent_id").map(|parent| TaskRef::by_id(&path, parent));
        let section = str_field(row, "section").map(str::to_owned);
        let placement = || match &parent {
            Some(parent) => Placement { parent: Some(parent.clone()), ..Placement::default() },
            None => Placement { section: section.clone(), ..Placement::default() },
        };
        let Some(task) = index.by_id.get(id) else {
            if deleted {
                continue;
            }
            actions.add(&path, &placement(), &new_task_of(row, zone), str_field(row, "notes").unwrap_or_default())?;
            continue;
        };
        let reference = TaskRef { path: task.path.clone(), line: task.line, raw: task.raw.clone(), id: Some(id.to_owned()) };
        if deleted {
            actions.remove(&reference)?;
            continue;
        }
        let (patch, description) = line_patch(task, row, zone);
        if !patch.is_empty() || description.is_some() {
            actions.update(&reference, &patch, description.as_deref())?;
        }
        let parent_now = index.parent_of(task).and_then(|p| p.id.clone());
        if task.path != path || task.section.as_deref() != str_field(row, "section") || parent_now.as_deref() != str_field(row, "parent_id")
        {
            actions.move_to(&reference, &path, &placement())?;
        }
    }
    Ok(())
}

/// Tokens kept in app data, readable only by the user (`tokens.json`, 0600),
/// never in the vault and never sent back to the interface.
pub struct TokenStore {
    file: PathBuf,
}

impl TokenStore {
    pub fn new(directory: &Path) -> TokenStore {
        TokenStore { file: directory.join("tasks").join("tokens.json") }
    }

    fn read(&self) -> serde_json::Map<String, Value> {
        std::fs::read_to_string(&self.file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    }

    pub fn set(&self, vault: &str, token: Option<&str>) -> Result<(), String> {
        let mut tokens = self.read();
        let key = vault_hash(vault);
        match token.map(str::trim).filter(|t| !t.is_empty()) {
            Some(token) => {
                tokens.insert(key, json!({ "encrypted": false, "value": token }));
            }
            None => {
                tokens.shift_remove(&key);
            }
        }
        let dir = self.file.parent().ok_or("No folder for the token.")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("The token couldn’t be saved: {e}"))?;
        let temporary = self.file.with_extension(format!("{}.tmp", std::process::id()));
        write_private(&temporary, &Value::Object(tokens).to_string()).map_err(|e| format!("The token couldn’t be saved: {e}"))?;
        std::fs::rename(&temporary, &self.file).map_err(|e| format!("The token couldn’t be saved: {e}"))
    }

    pub fn has(&self, vault: &str) -> bool {
        self.read().contains_key(&vault_hash(vault))
    }

    /// The token, or why there is none to use.
    pub fn get(&self, vault: &str) -> Result<Option<String>, String> {
        let Some(stored) = self.read().get(&vault_hash(vault)).cloned() else { return Ok(None) };
        if stored.get("encrypted").and_then(Value::as_bool) == Some(true) {
            // Tokens saved before 2026-10-03 were keychain-encrypted.
            return Err("Enter the sync token again in Settings → Tasks (it is now kept in app data, not the keychain).".into());
        }
        Ok(stored.get("value").and_then(Value::as_str).map(str::to_owned))
    }
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::memory::MemoryNotes;
    use crate::engine::{observe_local, plan_sync, rebase};
    use crate::ledger::{TaskData, with_completion};
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[test]
    fn checks_addresses() {
        assert_eq!(endpoint("https://life.example/api/", "/sync/push").unwrap(), "https://life.example/api/sync/push");
        assert_eq!(endpoint("http://localhost:8787", "/sync/pull").unwrap(), "http://localhost:8787/sync/pull");
        assert_eq!(endpoint("http://life.example", "/sync/pull").unwrap_err(), "The sync server must use https.");
        assert!(endpoint("not a url", "/sync/pull").is_err());
        assert_eq!(vault_hash("/vault").len(), 16);
    }

    #[test]
    fn keeps_tokens_private() {
        let dir = std::env::temp_dir().join(format!("organize-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = TokenStore::new(&dir);
        assert!(!store.has("/vault"));
        store.set("/vault", Some("secret")).unwrap();
        assert!(store.has("/vault"));
        assert_eq!(store.get("/vault").unwrap().as_deref(), Some("secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(dir.join("tasks/tokens.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        store.set("/vault", None).unwrap();
        assert!(!store.has("/vault"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in for the hub on localhost: a change log, the pushes it
    /// received, and the token it expects. Never the live server.
    #[derive(Default)]
    struct Hub {
        log: Vec<Value>,
        pushes: Vec<Value>,
        authorizations: Vec<String>,
    }

    fn serve(hub: Arc<Mutex<Hub>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    continue;
                }
                let mut length = 0;
                let mut authorization = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    let lower = line.to_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with("authorization:") {
                        authorization = line["authorization:".len()..].trim().to_owned();
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let mut hub = hub.lock().unwrap();
                hub.authorizations.push(authorization.clone());
                let (status, answer) = if authorization != "Bearer secret" {
                    (401, json!({ "error": "unauthorized" }))
                } else if request.contains("/sync/push") {
                    let changes = body["changes"].as_array().cloned().unwrap_or_default();
                    let through = changes.last().and_then(|c| c["sequence"].as_i64()).unwrap_or(0);
                    for change in &changes {
                        let mut entry = change.clone();
                        entry["sequence"] = json!(hub.log.len() + 1);
                        hub.log.push(entry);
                    }
                    hub.pushes.push(body);
                    (200, json!({ "acknowledgedThrough": through }))
                } else {
                    let cursor = body["cursor"].as_str().and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
                    let changes: Vec<Value> = hub.log.iter().skip(cursor).cloned().collect();
                    (200, json!({ "cursor": hub.log.len().to_string(), "changes": changes, "hasMore": false }))
                };
                let text = answer.to_string();
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        format!("http://127.0.0.1:{}", address.port())
    }

    /// One whole run against the stand-in, as the app's controller runs it.
    fn run(store: &mut TaskStore, notes: &mut MemoryNotes, transport: &dyn Transport, now: &str) -> Result<(), String> {
        let zone = store.zone;
        let index = TaskIndex::from_contents(
            "Tasks",
            &notes.files.iter().filter(|(p, _)| p.starts_with("Tasks/")).map(|(p, c)| (p.clone(), c.clone())).collect::<Vec<_>>(),
        );
        if let Some(next) = observe_local(&store.data, &index, now, zone) {
            store.set_data(next);
        }
        if let Some(through) = push(transport, &store.data.sync.client_id.clone(), &store.data.sync.outbox.clone())? {
            acknowledge(store, through);
        }
        let (pulled, cursor) = pull(transport, store.data.sync.cursor.clone().as_deref())?;
        let snapshot = store.data.clone();
        let plan = plan_sync(&snapshot, &pulled, cursor.as_deref().unwrap_or("0"), now);
        write_rows(store, notes, &index, &plan.write, "2026-10-05", zone)?;
        let current = store.data.clone();
        store.set_data(rebase(&current, &snapshot, &plan.data));
        if let Some(through) = push(transport, &store.data.sync.client_id.clone(), &store.data.sync.outbox.clone())? {
            acknowledge(store, through);
        }
        Ok(())
    }

    // tests/task-sync.test.ts › task data service, and test:task-routines' sync step
    #[test]
    fn syncs_against_a_local_stand_in_for_the_hub() {
        let hub = Arc::new(Mutex::new(Hub::default()));
        let url = serve(hub.clone());
        let zone = Zone::UsRules(-480);
        let mut notes = MemoryNotes { folder: "Tasks".into(), ..MemoryNotes::default() };
        notes.files.insert("Tasks/Inbox.md".into(), "- [ ] Call bank #errands 📅 2026-10-06 🆔 bank\n".into());
        notes.files.insert(
            "Tasks/Weekdays.md".into(),
            "## Morning\n- [ ] Shower #care ⏰ 07:30 ⏱ 20m 🔁 every weekday 📅 2026-10-05 🆔 shower\n".into(),
        );
        let data = with_completion(&TaskData::default(), "shower", "2026-10-05", "2026-10-05T14:40:00.000Z");
        let mut store = TaskStore::new("Tasks", data, zone, Arc::new(|| 1_791_186_300_000));
        // A wrong token is refused.
        let wrong = HttpTransport::new(&url, "nope").unwrap();
        assert_eq!(run(&mut store, &mut notes, &wrong, "2026-10-05T15:00:00.000Z").unwrap_err(), "The sync server refused the token.");
        let transport = HttpTransport::new(&url, "secret").unwrap();
        run(&mut store, &mut notes, &transport, "2026-10-05T15:00:00.000Z").unwrap();
        {
            let hub = hub.lock().unwrap();
            let sent: Vec<(String, String)> = hub
                .log
                .iter()
                .map(|c| (c["entityType"].as_str().unwrap().to_owned(), c["entityId"].as_str().unwrap().to_owned()))
                .collect();
            assert!(sent.contains(&("task".into(), "bank".into())) && sent.contains(&("task".into(), "shower".into())));
            assert!(sent.contains(&("task_completion".into(), "completion:shower:2026-10-05".into())));
            assert!(hub.authorizations.iter().all(|a| a == "Bearer secret" || a == "Bearer nope"));
        }
        assert!(store.data.sync.outbox.is_empty());
        // The phone adds a task and retimes Shower.
        {
            let mut hub = hub.lock().unwrap();
            let shower = hub.log.iter().rev().find(|c| c["entityId"] == "shower").unwrap()["payload"].clone();
            let mut retimed = shower.as_object().unwrap().clone();
            retimed.insert("time".into(), json!("08:00"));
            retimed["field_updated_at"]["time"] = json!("2026-10-05T16:00:00.000Z");
            retimed["updated_at"] = json!("2026-10-05T16:00:00.000Z");
            let mut walk = crate::rows::row([
                ("id", json!("walk")),
                ("title", json!("Walk")),
                ("notes", Value::Null),
                ("project", json!("Weekdays")),
                ("section", json!("Morning")),
                ("parent_id", Value::Null),
                ("labels", json!(["movement"])),
                ("priority", json!(4)),
                ("date", json!("2026-10-05")),
                ("time", json!("09:00")),
                ("duration", json!(30)),
                ("recurrence", Value::Null),
                ("starts_on", Value::Null),
                ("ends_on", Value::Null),
                ("completed_at", Value::Null),
                ("position", json!(5)),
                ("created_at", json!("2026-10-05T16:00:00.000Z")),
                ("deleted_at", Value::Null),
            ]);
            walk = crate::rows::stamp_row(None, walk, "2026-10-05T16:00:00.000Z");
            let sequence = hub.log.len() as i64;
            hub.log.push(json!({ "sequence": sequence + 1, "entityType": "task", "entityId": "shower", "operation": "upsert", "payload": retimed, "createdAt": "2026-10-05T16:00:00.000Z" }));
            hub.log.push(json!({ "sequence": sequence + 2, "entityType": "task", "entityId": "walk", "operation": "upsert", "payload": walk, "createdAt": "2026-10-05T16:00:00.000Z" }));
        }
        run(&mut store, &mut notes, &transport, "2026-10-05T17:00:00.000Z").unwrap();
        let weekdays = &notes.files["Tasks/Weekdays.md"];
        assert!(weekdays.contains("- [ ] Shower #care ⏰ 08:00 ⏱ 20m 🔁 every weekday 📅 2026-10-05 🆔 shower"), "{weekdays}");
        assert!(weekdays.contains("- [ ] Walk #movement ⏰ 09:00 ⏱ 30m 📅 2026-10-05 🆔 walk"), "{weekdays}");
        // The phone's changes aren't steps to undo here.
        assert!(!store.history.can_undo());
    }
}
