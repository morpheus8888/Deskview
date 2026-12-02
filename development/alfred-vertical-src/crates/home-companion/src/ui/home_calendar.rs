// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Bounded Home projection of the verified agenda, independent of notifications.
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data { pub events: Vec<Event> }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub start: i64, pub end: i64, pub all_day: bool,
    pub text: String, pub first_day: String, pub last_day: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub all_day: String, pub timed: String, pub more: String,
    pub count: usize, pub all_day_count: usize, pub timed_count: usize,
}
impl Data {
    pub fn from_reply(reply:&Value)->Self {
        let calendar:Vec<&Value>=reply["calendar"].as_array().into_iter().flatten().collect();
        let mut events:Vec<Event>=calendar.iter().filter_map(|v| {
            let start=v["starts_at"].as_i64()?;let end=v["ends_at"].as_i64()?;
            if start<=0 || end<start {return None;}
            Some(Event {start,end,all_day:v["all_day"]==true,text:v["text"].as_str()?.into(),first_day:v["start_day"].as_str().unwrap_or("").into(),last_day:v["last_day"].as_str().unwrap_or("").into()})
        }).collect();
        for j in reply["jobs"].as_array().into_iter().flatten() {
            let Some(start)=j["due_at"].as_i64().filter(|v|*v>0) else {continue};
            if calendar.iter().any(|e|e["job_id"].as_i64().is_some() && e["job_id"]==j["id"]) {continue;}
            if let Some(text)=j["text"].as_str() {events.push(Event {start,end:start,all_day:false,text:text.into(),..Default::default()});}
        }
        Self {events}
    }
    pub fn summarize(&self,now:i64,italian:bool,when:impl Fn(i64)->String,day:impl Fn(&str)->String)->View {
        let mut all:Vec<&Event>=self.events.iter().filter(|e|e.all_day && e.start<=now && now<e.end).collect();
        all.sort_by(|a,b|(a.end,a.start,&a.text).cmp(&(b.end,b.start,&b.text)));
        let mut timed:Vec<&Event>=self.events.iter().filter(|e|!e.all_day && ((e.start<=now && now<e.end) || (e.start>=now && e.start<=now.saturating_add(86400)))).collect();
        // An event in progress precedes future appointments. No title/name heuristics.
        timed.sort_by(|a,b|(a.start>now,a.start,&a.text).cmp(&(b.start>now,b.start,&b.text)));
        let all_day=all.first().map(|e| {
            let mut line=format!("{} · {}",if italian {"Tutto il giorno"} else {"All day"},e.text);
            if !e.last_day.is_empty() && e.last_day!=e.first_day {line.push_str(&format!(" · {} {}",if italian {"fino al"} else {"until"},day(&e.last_day)));}
            line
        }).unwrap_or_default();
        let timed_line=timed.first().map(|e| {
            let prefix=if e.start<=now && now<e.end {if italian {"In corso · "} else {"In progress · "}} else {""};
            format!("{prefix}{} · {}",when(e.start),e.text)
        }).unwrap_or_default();
        let count=all.len()+timed.len();let shown=usize::from(!all.is_empty())+usize::from(!timed.is_empty());
        View {all_day,timed:timed_line,more:if count>shown {format!("+{}",count-shown)} else {String::new()},count,all_day_count:all.len(),timed_count:timed.len()}
    }
}
/// Preserve socket message order: a catalog invalidates older data, never a later reply.
#[derive(Default)]
pub struct Updates {
    data: Option<Data>,
    scope: Option<String>,
}
impl Updates {
    pub fn catalog(&mut self, current_scope: &str, catalog: &Value) -> bool {
        let scope = if catalog["ready"] == true { catalog["scope"].as_str().unwrap_or("") } else { "" };
        if scope.is_empty() || self.scope.as_deref().unwrap_or(current_scope) != scope {
            self.scope = Some(scope.to_string());
            self.data = Some(Data::default());
            true
        } else { false }
    }
    pub fn reply(&mut self, reply: &Value) { self.data = Some(Data::from_reply(reply)); }
    pub fn disconnected(&mut self) {
        self.scope = Some(String::new());
        self.data = Some(Data::default());
    }
    pub fn apply(self, data: &mut Data, scope: &mut String) -> bool {
        let mut changed = false;
        if let Some(next) = self.scope { if *scope != next { *scope = next; changed = true; } }
        if let Some(next) = self.data { if *data != next { *data = next; changed = true; } }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;use serde_json::json;
    #[test]
    fn catalog_and_agenda_in_one_drain_keep_the_later_snapshot() {
        for scope in ["ha.example/account-17", "other.example/account-82"] {
            let mut data = Data::default(); let mut owner = String::new();
            let mut updates = Updates::default();
            assert!(updates.catalog(&owner, &json!({"ready":true,"scope":scope})));
            updates.reply(&json!({"jobs":[],"calendar":[{"starts_at":100,"ends_at":400,"all_day":true,"text":"Active project"}]}));
            assert!(updates.apply(&mut data, &mut owner));
            assert_eq!(owner, scope);
            assert_eq!(data.summarize(200,false,|_|String::new(),str::to_string).count, 1);
            let mut updates = Updates::default();
            updates.reply(&json!({"jobs":[],"calendar":[{"starts_at":100,"ends_at":400,"all_day":true,"text":"Renamed project"}]}));
            assert!(!updates.catalog(&owner,&json!({"ready":true,"scope":scope})));
            assert!(updates.apply(&mut data,&mut owner),"Unchanged notification count still updates agenda text");
            assert_eq!(data.events[0].text,"Renamed project");
        }
    }
    #[test]
    fn account_invalidation_empty_results_and_reconnects_do_not_retain_old_data() {
        let mut data=Data::default();let mut owner="server-a/user-a".to_string();
        let mut updates=Updates::default();
        updates.reply(&json!({"calendar":[{"starts_at":100,"ends_at":400,"all_day":true,"text":"Old account"}]}));
        assert!(updates.catalog(&owner,&json!({"ready":true,"scope":"server-b/user-z"})));
        updates.apply(&mut data,&mut owner);
        assert!(data.events.is_empty(),"A reply preceding the account change is discarded");
        let mut updates=Updates::default();updates.disconnected();updates.apply(&mut data,&mut owner);
        assert!(owner.is_empty());
        let mut updates=Updates::default();
        updates.catalog(&owner,&json!({"ready":false,"state":"waiting"}));
        updates.catalog(&owner,&json!({"ready":true,"scope":"server-b/user-z"}));
        updates.reply(&json!({"jobs":[],"calendar":[]}));updates.apply(&mut data,&mut owner);
        assert!(data.events.is_empty());assert_eq!(owner,"server-b/user-z");
    }
    #[test]
    fn all_day_overlap_exclusive_end_and_24_hour_timed_window_are_distinct() {
        let data=Data {events:vec![
            Event {start:100,end:400,all_day:true,text:"Project period".into(),first_day:"2026-11-01".into(),last_day:"2026-11-30".into()},
            Event {start:300,end:500,all_day:true,text:"Tomorrow only".into(),..Default::default()},
            Event {start:150,end:250,text:"Active visit".into(),..Default::default()},
            Event {start:400,end:450,text:"Next visit".into(),..Default::default()},
            Event {start:90000,end:91000,text:"Later".into(),..Default::default()},
        ]};
        let v=data.summarize(200,false,|v|format!("at {v}"),str::to_string);
        assert_eq!((v.all_day_count,v.timed_count,v.count),(1,2,3));assert_eq!(v.more,"+1");
        assert!(v.all_day.contains("until 2026-11-30"));assert!(v.timed.contains("Active visit"));assert!(v.timed.starts_with("In progress"));
        let v=data.summarize(400,true,|v|v.to_string(),str::to_string);
        assert!(!v.all_day.contains("Project period"));assert!(v.all_day.contains("Tomorrow only"));
    }
    #[test]
    fn source_metadata_not_names_controls_classification_and_notifications_are_deduplicated() {
        let value=json!({"calendar":[{"starts_at":100,"ends_at":400,"all_day":true,"text":"Arbitrary calendar name","job_id":9},{"starts_at":250,"ends_at":300,"all_day":false,"text":"All day in the title","job_id":10}],"jobs":[{"id":9,"due_at":200,"text":"Arbitrary calendar name"},{"id":10,"due_at":250,"text":"All day in the title"},{"id":11,"due_at":260,"text":"Local reminder"},{"id":12,"due_at":270,"source":"calendar","text":"Snoozed alert"}]});
        let data=Data::from_reply(&value);assert_eq!(data.events.len(),4);
        let v=data.summarize(150,true,|v|v.to_string(),str::to_string);assert_eq!((v.all_day_count,v.timed_count),(1,3));assert_eq!(v.more,"+2");
        assert_eq!(Data::from_reply(&json!({})).summarize(150,false,|_|"".into(),str::to_string).count,0);
    }
    #[test]
    fn future_all_day_and_finished_timed_events_do_not_populate_home() {
        let data=Data {events:vec![Event{start:300,end:400,all_day:true,..Default::default()},Event{start:100,end:200,..Default::default()}]};
        assert_eq!(data.summarize(200,false,|_|"".into(),str::to_string).count,0);
    }
}
