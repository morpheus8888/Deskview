// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Provider-independent discovery and explicit preferences, scoped to HA server and account.
use crate::{clock, jobs};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Deprecated, accepted for upgrades only; never used to discover or select calendars.
    #[serde(skip_serializing)]
    pub dashboard: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub code: String,
    pub checked_at: i64,
    pub calendars: usize,
    pub events: usize,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            code: "waiting".into(),
            checked_at: 0,
            calendars: 0,
            events: 0,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub missing: bool,
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct Catalog {
    pub ready: bool,
    pub scope: String,
    pub account: String,
    pub checked_at: i64,
    pub configured: bool,
    pub revision: u64,
    pub selected: Vec<String>,
    pub entries: Vec<Entry>,
    #[serde(skip)]
    pub epoch: u64,
}

pub const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS calendar_jobs (event_key TEXT PRIMARY KEY, job_id INTEGER NOT NULL, start_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS calendar_preferences (scope TEXT PRIMARY KEY, selected TEXT NOT NULL, revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS calendar_sources (job_id INTEGER PRIMARY KEY, entity_id TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS calendar_agenda (event_key TEXT PRIMARY KEY, entity_id TEXT NOT NULL, starts_at INTEGER NOT NULL, ends_at INTEGER NOT NULL, due_at INTEGER NOT NULL, all_day INTEGER NOT NULL, text TEXT NOT NULL, start_day TEXT NOT NULL, last_day TEXT NOT NULL);
";
pub fn scope(url: &str, user: &str) -> String {
    // Exact serialized tuple avoids collisions and never depends on a display name.
    serde_json::to_string(&(url.trim().trim_end_matches('/'), user)).unwrap()
}
pub fn valid_id(id: &str) -> bool {
    id.starts_with("calendar.")
        && id.len() > 9
        && id.len() <= 255
        && id[9..]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
pub fn discover(states: &Value) -> Result<Vec<Entry>, &'static str> {
    let states = states.as_array().ok_or("events")?;
    let mut entries = Vec::new();
    let mut ids = BTreeSet::new();
    for state in states {
        let Some(id) = state["entity_id"].as_str().filter(|id| valid_id(id)) else {
            continue;
        };
        if !ids.insert(id.to_string()) {
            continue;
        }
        let name = state
            .pointer("/attributes/friendly_name")
            .and_then(Value::as_str)
            .unwrap_or(id);
        entries.push(Entry {
            id: id.into(),
            name: crate::safety::sanitize(name, 120),
            available: matches!(state["state"].as_str(), Some("on" | "off")),
            missing: false,
        });
    }
    if entries.len() > 512 {
        return Err("too_many");
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    Ok(entries)
}
pub fn preference(db: &Connection, scope: &str) -> rusqlite::Result<Option<(Vec<String>, u64)>> {
    let row: Option<(String, u64)> = db
        .query_row(
            "SELECT selected,revision FROM calendar_preferences WHERE scope=?1",
            params![scope],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(s, revision)| {
        serde_json::from_str(&s)
            .map(|ids| (ids, revision))
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
    })
    .transpose()
}
pub fn save_preference(
    db: &Connection,
    catalog: &Catalog,
    scope: &str,
    revision: u64,
    ids: &[String],
) -> Result<Vec<String>, String> {
    if !catalog.ready || scope != catalog.scope {
        return Err("account_changed".into());
    }
    if revision != catalog.revision {
        return Err("changed".into());
    }
    let selected: BTreeSet<String> = ids.iter().cloned().collect();
    if selected.len() > 32 {
        return Err("too_many".into());
    }
    if selected
        .iter()
        .any(|id| !valid_id(id) || !catalog.entries.iter().any(|e| e.id == *id))
    {
        return Err("unknown_calendar".into());
    }
    let selected: Vec<String> = selected.into_iter().collect();
    let current = preference(db, scope).map_err(|_| "storage")?;
    if current.as_ref().map_or(0, |(_, r)| *r) != revision {
        return Err("changed".into());
    }
    db.execute("INSERT INTO calendar_preferences(scope,selected,revision) VALUES (?1,?2,?3) ON CONFLICT(scope) DO UPDATE SET selected=excluded.selected,revision=excluded.revision",params![scope,serde_json::to_string(&selected).unwrap(),revision+1]).map_err(|_|"storage")?;
    Ok(selected)
}
/// Discard only removed calendars; keep identities and cancellations for retained calendars.
pub fn retain(db: &Connection, selected: &[String]) -> rusqlite::Result<Vec<i64>> {
    let tx = db.unchecked_transaction()?;
    let mappings: Vec<(String, i64)> = {
        let mut s = tx.prepare("SELECT event_key,job_id FROM calendar_jobs")?;
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (key, id) in &mappings {
        if let Ok(parts) = serde_json::from_str::<Vec<String>>(key) {
            if let Some(entity) = parts.first() {
                tx.execute(
                    "INSERT OR IGNORE INTO calendar_sources VALUES (?1,?2)",
                    params![id, entity],
                )?;
            }
        }
    }
    let origins: Vec<(i64, String)> = {
        let mut s = tx.prepare("SELECT job_id,entity_id FROM calendar_sources")?;
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut withdrawn = Vec::new();
    for (id, entity) in origins {
        if !selected.contains(&entity) && jobs::cancel(&tx, id)? > 0 {
            withdrawn.push(id);
        }
    }
    for (key, id) in mappings {
        let entity: Option<String> = tx
            .query_row(
                "SELECT entity_id FROM calendar_sources WHERE job_id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if entity.is_some_and(|id| !selected.contains(&id)) {
            tx.execute("DELETE FROM calendar_jobs WHERE event_key=?1", params![key])?;
        }
    }
    let removed: Vec<String> = {
        let mut q=tx.prepare("SELECT DISTINCT entity_id FROM calendar_agenda")?;
        q.query_map([], |r|r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in removed { if !selected.contains(&id) { tx.execute("DELETE FROM calendar_agenda WHERE entity_id=?1",params![id])?; } }
    tx.commit()?;
    Ok(withdrawn)
}
pub fn available(states: &Value, ids: &[String]) -> Result<(), &'static str> {
    let entries = discover(states)?;
    if ids
        .iter()
        .any(|id| !entries.iter().any(|e| e.id == *id && e.available))
    {
        return Err("unavailable");
    }
    Ok(())
}

pub fn utc(at: i64) -> String {
    let t = at as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::gmtime_r(&t, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

/// All-day events get one reminder at 09:00 on their first day. libc resolves DST
/// for that date instead of reusing today's UTC offset.
fn start_time(raw: &str) -> Option<i64> {
    if let Some(t) = clock::parse_rfc3339(raw) {
        return Some(t);
    }
    let date_only = raw.len() == 10;
    let naive = if date_only {
        format!("{raw}T09:00:00Z")
    } else {
        format!("{raw}Z")
    };
    let validated = clock::parse_rfc3339(&naive)?;
    let t = validated as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::gmtime_r(&t, &mut tm);
    }
    tm.tm_isdst = -1;
    let local = unsafe { libc::mktime(&mut tm) };
    (local >= 0).then_some(local as i64)
}

#[derive(Debug, Clone, Default)]
pub struct Event {
    key: String,
    due: i64,
    text: String,
    starts_at: i64,
    ends_at: i64,
    all_day: bool,
    entity_id: String,
    start_day: String,
    last_day: String,
}

/// Parse the complete snapshot first. Partial or malformed data must not cancel jobs.
pub fn parse_response(
    result: &Value,
    ids: &[String],
    start: i64,
    end: i64,
) -> Result<Vec<Event>, &'static str> {
    let response = result.get("response").ok_or("events")?;
    let mut out = Vec::new();
    for id in ids {
        let events = response[id]["events"].as_array().ok_or("events")?;
        if events.len() > 1000 {
            return Err("too_many");
        }
        for e in events {
            let raw = e["start"].as_str().ok_or("events")?;
            let due = start_time(raw).ok_or("events")?;
            let starts_at = match e["starts_at"].as_str() { Some(raw) => start_time(raw).ok_or("events")?, None => due };
            let ends_at = match e["end"].as_str() { Some(raw) => start_time(raw).ok_or("events")?, None => due };
            if ends_at < starts_at { return Err("events"); }
            // HA returns overlapping events too. An appointment already in progress
            // belongs in the agenda even when its one notification is in the past.
            if (due < start && ends_at <= start) || starts_at >= end {
                continue;
            }
            let text = e["summary"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("events")?;
            let text = crate::safety::sanitize(text, 200);
            let uid = e["uid"].as_str().unwrap_or(text.as_str());
            let recurrence = e["recurrence_id"]
                .as_str()
                .or_else(|| e["_identity_start"].as_str())
                .unwrap_or(raw);
            let key = serde_json::to_string(&(id, uid, recurrence)).map_err(|_| "events")?;
            out.push(Event { key, due, text, starts_at, ends_at, all_day:e["all_day"].as_bool().unwrap_or(raw.len()==10), entity_id:id.clone(), start_day:e["start_day"].as_str().unwrap_or("").into(), last_day:e["last_day"].as_str().unwrap_or("").into() });
        }
    }
    if out.len() > 1000 {
        return Err("too_many");
    }
    Ok(out)
}

/// Durable identities preserve acknowledgement/cancellation through restarts and repeated
/// polling. Reconcile only after a complete successful read; preserve jobs on an outage.
pub fn reconcile(
    db: &Connection,
    events: &[Event],
    start: i64,
    end: i64,
    at: i64,
) -> rusqlite::Result<Vec<i64>> {
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM calendar_agenda", [])?;
    for e in events {
        tx.execute("INSERT OR REPLACE INTO calendar_agenda VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![e.key,e.entity_id,e.starts_at,e.ends_at,e.due,e.all_day,e.text,e.start_day,e.last_day])?;
    }
    let keys: BTreeSet<&str> = events.iter().map(|e| e.key.as_str()).collect();
    let old: Vec<(String, i64)> = {
        let mut s = tx.prepare(
            "SELECT event_key,job_id FROM calendar_jobs WHERE start_at>=?1 AND start_at<?2",
        )?;
        s.query_map(params![start, end], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut withdrawn = Vec::new();
    for (key, id) in old {
        if !keys.contains(key.as_str()) && jobs::cancel(&tx, id)? > 0 {
            withdrawn.push(id);
        }
    }
    for e in events {
        let existing: Option<i64> = tx
            .query_row(
                "SELECT job_id FROM calendar_jobs WHERE event_key=?1",
                params![e.key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            tx.execute(
                "UPDATE jobs SET due_at=?2,text=?3 WHERE id=?1 AND status='pending'",
                params![id, e.due, e.text],
            )?;
            tx.execute(
                "UPDATE calendar_jobs SET start_at=?2 WHERE event_key=?1",
                params![e.key, e.due],
            )?;
        } else if e.due >= at {
            let id = jobs::add(&tx, e.due, "", &e.text, "card_then_voice", "calendar", at)?;
            tx.execute(
                "INSERT INTO calendar_jobs VALUES (?1,?2,?3)",
                params![e.key, id, e.due],
            )?;
        }
    }
    // Old mappings can be discarded once their occurrences can no longer be fetched.
    tx.execute(
        "DELETE FROM calendar_jobs WHERE start_at<?1",
        params![at - 7 * 86400],
    )?;
    for e in events {
        if let Ok(parts) = serde_json::from_str::<Vec<String>>(&e.key) {
            if let Some(entity) = parts.first() {
                tx.execute("INSERT OR IGNORE INTO calendar_sources(job_id,entity_id) SELECT job_id,?2 FROM calendar_jobs WHERE event_key=?1",params![e.key,entity])?;
            }
        }
    }
    tx.commit()?;
    Ok(withdrawn)
}

#[derive(Debug, Clone, Serialize)]
pub struct AgendaItem {
    pub starts_at: i64,
    pub ends_at: i64,
    pub all_day: bool,
    pub text: String,
    pub job_id: Option<i64>,
    pub job_status: Option<String>,
    pub start_day: String,
    pub last_day: String,
}
/// Ongoing and future events are visible independently of notification delivery.
pub fn agenda(db: &Connection, at: i64) -> rusqlite::Result<Vec<AgendaItem>> {
    let mut q=db.prepare("SELECT a.starts_at,a.ends_at,a.all_day,a.text,j.job_id,n.status,a.start_day,a.last_day FROM calendar_agenda a LEFT JOIN calendar_jobs j ON j.event_key=a.event_key LEFT JOIN jobs n ON n.id=j.job_id WHERE a.ends_at>?1 OR a.starts_at>=?1 ORDER BY a.starts_at,a.text")?;
    q.query_map(params![at],|r|Ok(AgendaItem {starts_at:r.get(0)?,ends_at:r.get(1)?,all_day:r.get(2)?,text:r.get(3)?,job_id:r.get(4)?,job_status:r.get(5)?,start_day:r.get(6)?,last_day:r.get(7)?}))?.collect()
}

pub fn clear(db: &Connection) -> rusqlite::Result<Vec<i64>> {
    let tx = db.unchecked_transaction()?;
    let ids: Vec<i64> = {
        let mut s = tx.prepare(
            "SELECT id FROM jobs WHERE source='calendar' AND status IN ('pending','delivered')",
        )?;
        s.query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    tx.execute("UPDATE jobs SET status='cancelled' WHERE source='calendar' AND status IN ('pending','delivered')",[])?;
    tx.execute("DELETE FROM calendar_jobs", [])?;
    tx.execute("DELETE FROM calendar_agenda", [])?;
    tx.commit()?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn arbitrary_names_and_two_servers_accounts_have_independent_explicit_preferences() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(jobs::SCHEMA).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let states = json!([{"entity_id":"calendar.work_7","state":"off","attributes":{"friendly_name":"Team"}}, {"entity_id":"calendar.family_42","state":"unavailable"}]);
        let entries = discover(&states).unwrap();
        assert_eq!(entries.len(), 2);
        let a = scope("http://ha.example:8123", "user-a");
        let b = scope("http://ha.example:8123", "user-b");
        let c = scope("http://other.example:8123", "user-a");
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert!(preference(&db, &a).unwrap().is_none());
        let catalog = Catalog {
            ready: true,
            scope: a.clone(),
            entries,
            ..Default::default()
        };
        save_preference(&db, &catalog, &a, 0, &["calendar.work_7".into()]).unwrap();
        assert_eq!(preference(&db, &a).unwrap().unwrap().0, ["calendar.work_7"]);
        assert!(preference(&db, &b).unwrap().is_none());
        assert!(preference(&db, &c).unwrap().is_none());
        assert!(save_preference(&db, &catalog, &b, 0, &[]).is_err());
        assert!(
            save_preference(&db, &catalog, &a, 0, &[]).is_err(),
            "Stale revision rejected"
        );
        let catalog = Catalog {
            revision: 1,
            ..catalog
        };
        save_preference(&db, &catalog, &a, 1, &[]).unwrap();
        assert!(
            preference(&db, &a).unwrap().unwrap().0.is_empty(),
            "Explicitly disabled survives reload"
        );
    }
    #[test]
    fn removing_one_calendar_withdraws_its_snooze_only() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(jobs::SCHEMA).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let events = vec![
            Event {
                key: serde_json::to_string(&("calendar.one", "a", "200")).unwrap(),
                due: 200,
                text: "One".into(),
                ..Default::default()
            },
            Event {
                key: serde_json::to_string(&("calendar.two", "b", "200")).unwrap(),
                due: 200,
                text: "Two".into(),
                ..Default::default()
            },
        ];
        reconcile(&db, &events, 0, 1000, 100).unwrap();
        let first = jobs::pending(&db).unwrap()[0].id;
        let second = jobs::pending(&db).unwrap()[1].id;
        jobs::pass(&db, 200, false, 120, false).unwrap();
        let child = jobs::snooze(&db, first, 10, 200).unwrap().unwrap();
        let local = jobs::add(&db, 500, "", "Local", "card", "voice", 200).unwrap();
        let withdrawn = retain(&db, &["calendar.two".into()]).unwrap();
        assert!(withdrawn.contains(&child));
        assert_eq!(jobs::get(&db, child).unwrap().unwrap().status, "cancelled");
        assert_eq!(jobs::get(&db, second).unwrap().unwrap().status, "delivered");
        assert_eq!(jobs::get(&db, local).unwrap().unwrap().status, "pending");
    }

    #[test]
    fn ongoing_calendar_events_remain_visible_without_a_late_notification() {
        let db=Connection::open_in_memory().unwrap();db.execute_batch(jobs::SCHEMA).unwrap();db.execute_batch(SCHEMA).unwrap();
        let ids=vec!["calendar.project_73".into()];
        let response=json!({"response":{"calendar.project_73":{"events":[{"uid":"duration","summary":"Project period","start":"2026-11-01T09:00:00Z","starts_at":"2026-11-01T00:00:00Z","end":"2026-12-01T00:00:00Z","all_day":true}]}}});
        let at=clock::parse_rfc3339("2026-11-16T20:00:00Z").unwrap();
        let events=parse_response(&response,&ids,at-3600,at+7*86400).unwrap();
        assert_eq!(events.len(),1);
        reconcile(&db,&events,at-3600,at+7*86400,at).unwrap();
        assert_eq!(jobs::count_pending(&db),0,"No notification is invented in the past");
        assert_eq!(agenda(&db,at).unwrap().len(),1);
        reconcile(&db,&events,at-3600,at+7*86400,at+60).unwrap();
        assert_eq!(agenda(&db,at).unwrap().len(),1,"Polling never duplicates the entry");
        assert!(agenda(&db,clock::parse_rfc3339("2026-12-01T00:00:00Z").unwrap()).unwrap().is_empty(),"End is exclusive");
        retain(&db,&[]).unwrap();assert!(agenda(&db,at).unwrap().is_empty());
        reconcile(&db,&events,at-3600,at+7*86400,at).unwrap();
        clear(&db).unwrap();assert!(agenda(&db,at).unwrap().is_empty());
    }
    #[test]
    fn complete_response_dates_offsets_and_unavailability() {
        let ids = vec!["calendar.personal".into()];
        let result = json!({"response":{"calendar.personal":{"events":[{"summary":"Visit","start":"2026-11-20T10:00:00+01:00"},{"summary":"Day","start":"2026-11-21"}]}}});
        let events = parse_response(&result, &ids, 0, i64::MAX).unwrap();
        assert_eq!(
            events[0].due,
            clock::parse_rfc3339("2026-11-20T09:00:00Z").unwrap()
        );
        assert_eq!(clock::local(events[1].due).minute, 9 * 60);
        assert!(parse_response(&json!({"response":{}}), &ids, 0, i64::MAX).is_err());
        assert!(
            available(
                &json!([{"entity_id":"calendar.personal","state":"unavailable"}]),
                &ids
            )
            .is_err()
        );
        assert!(
            available(
                &json!([{"entity_id":"calendar.personal","state":"off"}]),
                &ids
            )
            .is_ok()
        );
        assert!(start_time("2026-02-30").is_none());
    }
    #[test]
    fn repeated_sync_restart_ack_cancel_edit_delete_and_account_switch() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(jobs::SCHEMA).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let mut e = Event {
            key: "one".into(),
            due: 200,
            text: "Appointment".into(),
                ..Default::default()
        };
        reconcile(&db, &[e.clone()], 0, 1000, 100).unwrap();
        let id = jobs::pending(&db).unwrap()[0].id;
        reconcile(&db, &[e.clone()], 0, 1000, 100).unwrap();
        assert_eq!(jobs::count_pending(&db), 1);
        e.text = "Changed title".into();
        reconcile(&db, &[e.clone()], 0, 1000, 100).unwrap();
        assert_eq!(jobs::get(&db, id).unwrap().unwrap().text, "Changed title");
        jobs::pass(&db, 200, false, 120, false).unwrap();
        jobs::ack(&db, id).unwrap();
        reconcile(&db, &[e.clone()], 0, 1000, 201).unwrap();
        assert_eq!(jobs::count_pending(&db), 0);
        let other = Event {
            key: "two".into(),
            due: 300,
            text: "Other".into(),
                ..Default::default()
        };
        reconcile(&db, &[e.clone(), other.clone()], 0, 1000, 201).unwrap();
        let other_id = jobs::pending(&db).unwrap()[0].id;
        assert_eq!(
            reconcile(&db, &[e.clone()], 0, 1000, 201).unwrap(),
            [other_id]
        );
        reconcile(&db, &[e, other], 0, 1000, 201).unwrap();
        assert_eq!(jobs::count_pending(&db), 0);
        jobs::add(&db, 400, "", "Local reminder", "card", "voice", 201).unwrap();
        clear(&db).unwrap();
        assert_eq!(jobs::count_pending(&db), 1);
    }
}
