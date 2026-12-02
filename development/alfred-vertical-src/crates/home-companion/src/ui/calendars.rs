// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Native, account-bound calendar choices. RPCs run on the existing brain request thread.
use serde_json::{Value, json};
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub selected: bool,
    pub available: bool,
    pub missing: bool,
}
#[derive(Debug, Clone, Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub account: String,
    pub status: String,
    pub title: String,
    pub intro: String,
    pub refresh: String,
    pub save: String,
    pub ready: bool,
    pub busy: bool,
}
#[derive(Default)]
pub struct Settings {
    pub view: View,
    pub status_key: &'static str,
    scope: String,
    revision: u64,
    dirty: bool,
}
impl Settings {
    pub fn open(&mut self) {
        self.dirty = false;
        self.view = View {
            busy: true,
            ..Default::default()
        };
        self.status_key = "calendar_loading";
    }
    pub fn accept(&mut self, catalog: &Value) {
        if catalog["ready"] != true {
            self.view = View::default();
            self.scope.clear();
            self.dirty = false;
            self.status_key = match catalog["state"].as_str() {
                Some("authentication" | "connection" | "stale" | "timezone") => "calendar_offline",
                _ => "calendar_loading",
            };
            return;
        }
        let scope = catalog["scope"].as_str().unwrap_or("");
        let revision = catalog["revision"].as_u64().unwrap_or(0);
        let preserve = self.dirty && self.scope == scope && self.revision == revision;
        let chosen: Vec<String> = if preserve {
            self.view
                .rows
                .iter()
                .filter(|r| r.selected)
                .map(|r| r.id.clone())
                .collect()
        } else {
            catalog["selected"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        };
        if !preserve {
            self.dirty = false;
        }
        self.scope = scope.into();
        self.revision = revision;
        self.view.account = catalog["account"].as_str().unwrap_or("").into();
        self.view.rows = catalog["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| {
                let id = entry["id"].as_str().unwrap_or("").to_string();
                Row {
                    selected: chosen.contains(&id),
                    id,
                    name: entry["name"].as_str().unwrap_or("").into(),
                    available: entry["available"] == true,
                    missing: entry["missing"] == true,
                    detail: String::new(),
                }
            })
            .collect();
        self.view.ready = true;
        self.view.busy = false;
        self.status_key = if self.view.rows.is_empty() {
            "calendar_empty"
        } else if self.dirty {
            "calendar_unsaved"
        } else {
            "calendar_hint"
        };
    }
    pub fn toggle(&mut self, index: i32) {
        if !self.view.ready || self.view.busy {
            return;
        }
        let count = self.view.rows.iter().filter(|r| r.selected).count();
        let Some(row) = usize::try_from(index)
            .ok()
            .and_then(|i| self.view.rows.get_mut(i))
        else {
            return;
        };
        if !row.selected && count >= 32 {
            self.status_key = "calendar_limit";
            return;
        }
        row.selected = !row.selected;
        self.dirty = true;
        self.status_key = "calendar_unsaved";
    }
    pub fn save(&mut self) -> Option<Value> {
        if !self.view.ready || self.view.busy {
            return None;
        }
        self.view.busy = true;
        self.status_key = "calendar_saving";
        Some(
            json!({"cmd":"calendar.select","scope":self.scope,"revision":self.revision,
            "selected":self.view.rows.iter().filter(|r|r.selected).map(|r|r.id.clone()).collect::<Vec<_>>()}),
        )
    }
    pub fn saved(&mut self, reply: &Value) {
        if reply["ok"] == true {
            self.dirty = false;
            self.accept(&reply["catalog"]);
            self.status_key = "calendar_saved";
        } else {
            self.fail(match reply["error"].as_str() {
                Some("account_changed" | "changed") => "calendar_account_changed",
                Some("too_many") => "calendar_limit",
                _ => "calendar_save_failed",
            });
        }
    }
    pub fn fail(&mut self, key: &'static str) {
        self.view.busy = false;
        self.view.ready = false;
        self.status_key = key;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn catalog(scope: &str, revision: u64) -> Value {
        json!({"ready":true,"scope":scope,"revision":revision,"account":"Example","selected":["calendar.x"],"entries":[{"id":"calendar.x","name":"Any name","available":true},{"id":"calendar.shared_42","name":"Shared","available":false}]})
    }
    #[test]
    fn arbitrary_calendars_save_refresh_and_account_switch() {
        let mut s = Settings::default();
        s.accept(&catalog("server-a/user-a", 0));
        s.toggle(1);
        s.accept(&catalog("server-a/user-a", 0));
        assert!(s.view.rows[1].selected, "Refresh keeps an unsaved draft");
        let request = s.save().unwrap();
        assert_eq!(
            request["selected"],
            json!(["calendar.x", "calendar.shared_42"])
        );
        s.saved(&json!({"ok":false,"error":"changed"}));
        assert_eq!(s.status_key, "calendar_account_changed");
        s.accept(&catalog("server-b/user-b", 0));
        assert!(
            !s.view.rows[1].selected,
            "Other accounts do not inherit a draft"
        );
        s.toggle(0);
        assert_eq!(
            s.save().unwrap()["selected"],
            json!([]),
            "Explicit empty choice disables sync"
        );
    }
}
