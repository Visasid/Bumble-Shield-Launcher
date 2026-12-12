use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Release,
    Download,
    Install,
    Error,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Notice {
    id: u64,
    kind: Kind,
    pub(super) title: String,
    pub(super) body: String,
    time: u64,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Inbox {
    initialized: bool,
    latest: [u64; 2],
    sequence: u64,
    read: u64,
    items: Vec<Notice>,
}

impl Inbox {
    pub(super) fn observe(
        &mut self,
        releases: [Option<(u64, &str, Option<&str>)>; 2],
    ) -> Vec<String> {
        let mut updates = Vec::new();
        for (index, release) in releases.into_iter().enumerate() {
            let Some((id, title, version)) = release else {
                continue;
            };
            if id <= self.latest[index] {
                continue;
            }
            self.latest[index] = id;
            if self.initialized {
                let name = match version {
                    Some(version) if !version.is_empty() => {
                        format!("{} · {version}", title)
                    }
                    _ => title.to_owned(),
                };
                updates.push(name.chars().filter(|c| !c.is_control()).take(120).collect());
            }
        }
        self.initialized = true;
        updates
    }

    pub(super) fn cursor(&self) -> (bool, [u64; 2]) {
        (self.initialized, self.latest)
    }

    pub(super) fn acknowledge(&mut self, id: u64, clear: bool) {
        self.read = self.read.max(id.min(self.sequence));
        if clear {
            self.items.retain(|item| item.id > id);
        }
    }

    pub(super) fn push(&mut self, kind: Kind, title: &str, body: &str) -> Notice {
        self.sequence += 1;
        let item = Notice {
            id: self.sequence,
            kind,
            title: title.into(),
            body: body.into(),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        self.items.insert(0, item.clone());
        self.items.truncate(30);
        item
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_snapshot_and_repeated_or_older_ids_are_silent() {
        let mut inbox = Inbox::default();
        let initial = [Some((8, "AirTech", Some("v3"))), None];
        assert!(inbox.observe(initial).is_empty());
        let next = [Some((9, "AirTech", Some("v4"))), Some((3, "SMP", None))];
        assert_eq!(inbox.observe(next), ["AirTech · v4", "SMP"]);
        let mut restored: Inbox =
            serde_json::from_slice(&serde_json::to_vec(&inbox).unwrap()).unwrap();
        assert!(restored.observe(initial).is_empty());
        assert!(restored.observe(next).is_empty());
        assert_eq!(restored.observe([None, Some((4, "SMP", None))]), ["SMP"]);
    }

    #[test]
    fn bounded_history_preserves_concurrent_arrivals() {
        let mut inbox = Inbox::default();
        for _ in 0..35 {
            inbox.push(Kind::Install, "title", "body");
        }
        assert_eq!(inbox.items.len(), 30);
        inbox.acknowledge(34, false);
        assert_eq!(inbox.read, 34);
        inbox.acknowledge(32, true);
        assert_eq!(inbox.items.len(), 3);
        assert_eq!(inbox.read, 34);
        inbox.acknowledge(35, true);
        assert!(inbox.items.is_empty());
        assert_eq!(inbox.push(Kind::Error, "title", "body").id, 36);
    }
}
