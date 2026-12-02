// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Two supported input paths. Pipeline IDs and registry ownership are authoritative, not labels.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode { Direct, Transcript }
impl Mode {
    pub fn parse(value: &str) -> Option<Self> {
        match value { "direct" => Some(Self::Direct), "transcript" => Some(Self::Transcript), _ => None }
    }
    pub fn id(self) -> &'static str { match self { Self::Direct => "direct", Self::Transcript => "transcript" } }
    pub(super) fn key(self) -> &'static str { match self { Self::Direct => "direct", Self::Transcript => "transcript" } }
}

pub(super) struct Listening<'a> {
    pub active: Option<&'a Value>,
    pub direct: Option<&'a Value>,
    pub mode: Option<Mode>,
}

fn owner<'a>(seen: &'a Seen, entity: &str) -> Option<&'a str> {
    seen.registry.iter().find(|e| s(e, "entity_id") == entity)
        .map(|e| s(e, "config_entry_id"))
}

/// Require a matching STT/conversation pair owned by the direct-audio integration.
pub(super) fn is_direct(seen: &Seen, pipeline: &Value) -> bool {
    let Some(entry) = owner(seen, s(pipeline, "conversation_engine")) else { return false };
    owner(seen, s(pipeline, "stt_engine")) == Some(entry)
        && seen.entry(entry).is_some_and(|e| s(e, "domain") == "alfred_audio")
}

pub(super) fn recognized(seen: &Seen, st: &State, p: &Value) -> Option<Mode> {
    if s(p, "id") == st.pipeline { Some(Mode::Transcript) }
    else if is_direct(seen, p) && (st.direct_pipeline.is_empty() || s(p, "id") == st.direct_pipeline) { Some(Mode::Direct) }
    else { None }
}

pub(super) fn healthy(seen: &Seen, p: &Value) -> bool {
    ["conversation_engine", "stt_engine", "tts_engine"].iter().all(|field| {
        let id = s(p, field);
        !id.is_empty() && (id == DEFAULT_AGENT || seen.state(id).is_some_and(|e| s(e, "state") != "unavailable"))
            && owner(seen, id).and_then(|id| seen.entry(id)).is_none_or(|e| entry_state(e) == "loaded")
    }) && p.get("prefer_local_intents") != Some(&json!(true))
}

pub(super) fn inspect<'a>(seen: &'a Seen, st: &State) -> Listening<'a> {
    let selection = seen.entity_of(&st.wyoming_entry, "-pipeline")
        .or_else(|| (!st.satellite_select.is_empty()).then(|| st.satellite_select.clone()));
    let current = selection.as_ref().map(|id| seen.current(id)).unwrap_or_default();
    let active = if current == "preferred" { seen.pipeline(&seen.preferred) }
        else {
            let mut matches = seen.pipelines.iter().filter(|p| s(p, "name") == current);
            let first = matches.next();
            if matches.next().is_none() { first } else { None }
        };
    let direct = if !st.direct_pipeline.is_empty() {
        seen.pipeline(&st.direct_pipeline).filter(|p| is_direct(seen, p))
    } else {
        let mut candidates = seen.pipelines.iter().filter(|p| is_direct(seen, p));
        let first = candidates.next();
        if candidates.next().is_none() { first } else { None }
    };
    let mode = active.and_then(|p| recognized(seen, st, p));
    Listening { active, direct, mode }
}

pub fn apply(api: &mut dyn Api, st: &mut State, file: &Path, mode: Mode) -> Result<(), String> {
    let seen = read(api)?;
    if !seen.is_admin { return Err("not_admin".into()) }
    let state = inspect(&seen, st);
    let target = match mode { Mode::Direct => state.direct, Mode::Transcript => seen.pipeline(&st.pipeline) }
        .ok_or("The selected listening mode is not configured")?;
    if !healthy(&seen, target) { return Err("The selected listening mode is unavailable".into()) }
    let selector = seen.entity_of(&st.wyoming_entry, "-pipeline").ok_or("The voice satellite is unavailable")?;
    let name = s(target, "name");
    if seen.pipelines.iter().filter(|p| s(p, "name") == name).count() != 1 { return Err("Ambiguous assistant names in Home Assistant".into()) }
    if !seen.options(&selector).iter().any(|n| n == name) { return Err("The selected assistant is not available on the satellite".into()) }
    let before = seen.current(&selector);
    select(api, &selector, name)?;
    let confirmed = wait_for(api, 5, |api| read(api).ok().filter(|fresh| fresh.current(&selector) == name).map(|_| ()));
    if confirmed.is_none() {
        let _ = select(api, &selector, &before);
        return Err("Home Assistant did not confirm the listening mode".into());
    }
    if mode == Mode::Direct { st.direct_pipeline = s(target, "id").to_string(); }
    st.save(file).map_err(|e| e.to_string())
}
