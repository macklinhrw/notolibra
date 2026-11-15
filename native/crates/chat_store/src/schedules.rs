//! Scheduled chat runs, stored beside the chats (`schedules.json` in the
//! vault's store folder; `chat_model::schedules`), written whole and
//! atomically: a handful of small records.

use crate::{ThreadStore, write_file};
use chat_model::schedules::Schedule;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    schedules: Vec<Schedule>,
}

impl ThreadStore {
    pub fn schedules_path(&self) -> PathBuf {
        self.dir().join("schedules.json")
    }

    /// The vault's schedules; none when the file is missing or unreadable.
    pub fn schedules(&self) -> Vec<Schedule> {
        std::fs::read(self.schedules_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<File>(&b).ok())
            .map(|f| f.schedules)
            .unwrap_or_default()
    }

    pub fn save_schedules(&self, schedules: &[Schedule]) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&File { format: crate::FORMAT, schedules: schedules.to_vec() })?;
        write_file(&self.schedules_path(), &bytes)
    }
}

#[cfg(test)]
mod tests {
    use chat_model::schedules::*;
    use chat_model::{ChatSettings, RuntimeMode};

    #[test]
    fn schedules_round_trip_beside_the_chats() {
        let root = std::env::temp_dir().join(format!("chat-schedules-{}", std::process::id()));
        let store = crate::ThreadStore::open(&root, "/vault").unwrap();
        assert!(store.schedules().is_empty());
        let schedule = Schedule {
            id: "s1".into(),
            title: "Morning".into(),
            prompt: "Plan my day".into(),
            enabled: true,
            kind: ScheduleKind::FixedTime { hour: 9, minute: 0, weekdays: vec![1, 2] },
            target: ScheduleTarget::Chat { id: "c1".into() },
            settings: ChatSettings { mode: RuntimeMode::AutoAcceptEdits, ..Default::default() },
            created_by: CreatedBy { chat: Some("c0".into()) },
            created_at: 1,
            updated_at: 2,
            next_run_at: Some(5),
            last_run_at: None,
            last_run_status: RunStatus::Deferred,
            last_run_error: None,
            last_chat: Some("c1".into()),
            run_count: 3,
        };
        store.save_schedules(std::slice::from_ref(&schedule)).unwrap();
        assert_eq!(store.schedules(), vec![schedule]);
        let _ = std::fs::remove_dir_all(root);
    }
}
