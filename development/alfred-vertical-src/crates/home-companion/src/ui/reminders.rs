// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Calendar visibility is independent of whether its one notification is still pending.
use serde_json::Value;
#[derive(Default, Debug)]
pub struct Rows {
    pub jobs: Vec<(i64, String, String)>,
    pub calendar: Vec<(i64, String, String)>,
    pub upcoming: Vec<(i64, String)>,
}
pub fn rows(reply: &Value, now: i64, italian: bool, date: impl Fn(i64)->String, time: impl Fn(i64)->String, day:impl Fn(&str)->String) -> Rows {
    let mut result=Rows::default();
    let events: Vec<&Value>=reply["calendar"].as_array().into_iter().flatten().collect();
    for event in &events {
        let start=event["starts_at"].as_i64().unwrap_or(0);
        let end=event["ends_at"].as_i64().unwrap_or(start);
        if start<now && end<=now {continue;}
        let all_day=event["all_day"]==true;
        let active=start<=now && end>now;
        let mut detail=if all_day {
            let last=if end>start {end-1} else {start};
            let start_day=event["start_day"].as_str().filter(|s|!s.is_empty()).map(&day).unwrap_or_else(||date(start));
            let last_day=event["last_day"].as_str().filter(|s|!s.is_empty()).map(&day).unwrap_or_else(||date(last));
            let span=if start_day==last_day {start_day} else {format!("{start_day} – {last_day}")};
            format!("{span} · {}",if italian {"Tutto il giorno"} else {"All day"})
        } else {format!("{} {}",date(start),time(start))};
        if active {detail=format!("{} · {detail}",if italian {"In corso"} else {"In progress"});}
        let id=if event["job_status"]=="pending" {event["job_id"].as_i64().unwrap_or(0)} else {0};
        if event["job_status"]=="cancelled" {
            detail=format!("{detail} · {}",if italian {"Avviso annullato"} else {"Notification cancelled"});
        }
        result.calendar.push((id,detail,event["text"].as_str().unwrap_or("").into()));
    }
    for job in reply["jobs"].as_array().into_iter().flatten() {
        let at=job["due_at"].as_i64().unwrap_or(0);
        let id=job["id"].as_i64().unwrap_or(0);
        let text=job["text"].as_str().unwrap_or("").to_string();
        result.upcoming.push((at,text.clone()));
        // The same calendar appointment has one row; snoozed child jobs remain visible.
        if !events.iter().any(|e| e["job_id"].as_i64()==Some(id)) {
            result.jobs.push((id,format!("{} {}",date(at),time(at)),text));
        }
    }
    result.upcoming.sort_by_key(|(at,_)|*at);
    result
}

/// Date-only events retain their HA calendar dates even when device/HA zones differ.
pub fn calendar_day(raw:&str, months:&[String])->String {
    let parts:Vec<&str>=raw.split('-').collect();
    if parts.len()!=3 {return raw.into();}
    let month=parts[1].parse::<usize>().ok().and_then(|m|m.checked_sub(1)).and_then(|m|months.get(m));
    match (parts[2].parse::<u32>(),month) {
        (Ok(day),Some(month))=>format!("{day} {}",month.chars().take(3).collect::<String>()),
        _=>raw.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ongoing_future_snoozed_and_local_items_are_visible_without_duplicates() {
        let value=json!({"calendar":[{"starts_at":100,"ends_at":300,"all_day":true,"text":"Shared event","job_id":9},{"starts_at":400,"ends_at":500,"text":"Future","job_id":10}],"jobs":[{"id":10,"due_at":400,"text":"Future"},{"id":11,"due_at":220,"text":"Snooze","source":"calendar"},{"id":12,"due_at":250,"text":"Local","source":"voice"}]});
        let r=rows(&value,200,false,|v|v.to_string(),|_|"10:00".into(),str::to_string);
        assert_eq!(r.calendar.len(),2);
        assert!(r.calendar[0].1.starts_with("In progress"));
        assert!(r.calendar[0].1.contains("299"),"All-day end is exclusive");
        assert_eq!(r.jobs.len(),2);
        assert_eq!(r.jobs[0].0,11);
        assert_eq!(r.upcoming.len(),3);
        let expired=rows(&value,600,true,|v|v.to_string(),|_|"".into(),str::to_string);
        assert!(expired.calendar.is_empty());
    }
}
