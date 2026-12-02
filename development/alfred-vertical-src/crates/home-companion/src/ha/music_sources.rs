// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Read the Music Assistant provider inventory through HA's authenticated app ingress.
use std::time::Duration;

use serde_json::{Value, json};

use super::setup::Api;

const DOMAIN: &str = "ytmusic_free";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum YoutubeMusic {
    #[default]
    Unchecked,
    Unconfigured,
    Unverified,
    Missing,
    SetupRequired,
    Disabled,
    Offline,
    Available,
}

pub(super) fn inspect(ha: &str, token: &str, entry: &str, entity_id: &str) -> (YoutubeMusic, Option<String>) {
    if entry.is_empty() || entity_id.is_empty() {
        return (YoutubeMusic::Unconfigured, None);
    }
    let Some((request, container)) = app_ingress(ha, token, entry, entity_id) else {
        return (YoutubeMusic::Unverified, None);
    };
    (inspect_inventory(request).unwrap_or(YoutubeMusic::Unverified), Some(container))
}

fn inspect_inventory(request: impl Fn(&str, Value) -> Option<Value>) -> Option<YoutubeMusic> {
    let loaded = request("providers", json!({}))?;
    let loaded = loaded.as_array()?;
    if loaded.iter().any(|row| row["domain"] == DOMAIN && row["available"] == true) {
        return Some(YoutubeMusic::Available);
    }
    let manifests = request("providers/manifests", json!({}))?;
    let configurations = if has_manifest(&manifests)? {
        request("config/providers", json!({"provider_domain":DOMAIN}))
    } else {
        None
    };
    classify(&manifests, configurations.as_ref())
}

pub(super) fn ingress<'a>(ha: &'a str, token: &str, entry: &str, entity_id: &str)
    -> Option<impl Fn(&str, Value) -> Option<Value> + 'a>
{
    app_ingress(ha, token, entry, entity_id).map(|(request, _)| request)
}

fn app_ingress<'a>(ha: &'a str, token: &str, entry: &str, entity_id: &str)
    -> Option<(impl Fn(&str, Value) -> Option<Value> + 'a, String)>
{
    let mut api = super::setup::HaApi::connect_for_catalogue(ha, token).ok()?;
    let entity = api.ws(json!({"type":"config/entity_registry/get","entity_id":entity_id})).ok()?;
    let devices = api.ws(json!({"type":"config/device_registry/list"})).ok()?;
    let host = registered_host(&entity, &devices, entry)?;
    let addons = supervisor(&mut api, "/addons", "get")?;
    let mut matched = None;
    for addon in addons.get("addons")?.as_array()? {
        let slug = addon["slug"].as_str()?;
        if !slug.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || !["music_assistant", "music_assistant_beta", "music_assistant_nightly", "music_assistant_dev"]
                .iter().any(|suffix| slug.split_once('_').is_some_and(|(_, name)| name == *suffix))
            || !host.split('.').next().is_some_and(|label| label == slug.replace('_', "-"))
        {
            continue;
        }
        let info = supervisor(&mut api, &format!("/addons/{slug}/info"), "get")?;
        if info["ingress"].as_bool() == Some(true) && (info["hostname"].as_str() == Some(&host)
            || info["dns"].as_array().is_some_and(|names| names.iter().any(|name| name.as_str() == Some(&host)))) {
            if matched.replace((info, format!("app_{slug}"))).is_some() {
                return None;
            }
        }
    }
    let (info, container) = matched?;
    let route = info["ingress_url"].as_str()?.trim_end_matches('/').to_owned();
    if !opaque(route.strip_prefix("/api/hassio_ingress/")?) {
        return None;
    }
    let session = supervisor(&mut api, "/ingress/session", "post")?;
    let session = session["session"].as_str()?.to_owned();
    if !opaque(&session) {
        return None;
    }
    Some((move |command: &str, args: Value| -> Option<Value> {
        let data = json!({"message_id":"alfred-sources","command":command,"args":args}).to_string();
        let reply = super::auth::http_with_header(ha, "POST", &format!("{route}/api"),
            Some(("Cookie", format!("ingress_session={session}"))),
            Some(("application/json", data.as_bytes())), 2 << 20, Duration::from_secs(6)).ok()?;
        if reply.status != 200 { return None; }
        serde_json::from_str(&reply.body).ok()
    }, container))
}

pub(super) fn youtube_item<'a>(uri: &'a str, kind: &str) -> Option<(&'a str, &'a str)> {
    let (provider, path) = uri.split_once("://")?;
    let suffix = provider.strip_prefix(DOMAIN)?;
    if !(suffix.is_empty() || suffix.strip_prefix("--").is_some_and(opaque)) {
        return None;
    }
    let (actual_kind, id) = path.split_once('/')?;
    if actual_kind != kind || id.len() > 512 || !id.split('|').all(opaque) {
        return None;
    }
    Some((provider, id))
}

pub(super) fn episodes(ha: &str, token: &str, entry: &str, entity: &str, show: &str) -> Option<Value> {
    let request = ingress(ha, token, entry, entity)?;
    let inventory = request("providers", json!({}))?;
    provider_episodes(&request, &inventory, show)
}

pub(super) fn provider_episodes(request: impl Fn(&str, Value) -> Option<Value>,
    inventory: &Value, show: &str) -> Option<Value>
{
    let (provider, id) = youtube_item(show, "podcast")?;
    if !inventory.as_array()?.iter().any(|row| row["domain"] == DOMAIN
        && row["instance_id"] == provider && row["available"] == true) {
        return None;
    }
    request("music/podcasts/podcast_episodes", json!({
        "item_id":id, "provider_instance_id_or_domain":provider
    }))
}

fn registered_host(entity: &Value, devices: &Value, entry: &str) -> Option<String> {
    if entity["platform"] != "music_assistant" || entity["config_entry_id"].as_str() != Some(entry) {
        return None;
    }
    let id = entity["device_id"].as_str()?;
    let device = devices.as_array()?.iter().find(|row| row["id"].as_str() == Some(id))?;
    if !device["config_entries"].as_array()?.iter().any(|id| id.as_str() == Some(entry)) {
        return None;
    }
    let url = device["configuration_url"].as_str()?.split('#').next()?;
    Some(super::endpoint(url).ok()?.host)
}

fn supervisor(api: &mut impl Api, endpoint: &str, method: &str) -> Option<Value> {
    api.ws(json!({"type":"supervisor/api","endpoint":endpoint,"method":method})).ok()
}

fn opaque(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn has_manifest(manifests: &Value) -> Option<bool> {
    let rows = manifests.as_array()?;
    (!rows.is_empty() && rows.iter().all(|row| row["domain"].is_string()))
        .then(|| rows.iter().any(|row| row["domain"] == DOMAIN))
}

fn classify(manifests: &Value, configurations: Option<&Value>) -> Option<YoutubeMusic> {
    if !has_manifest(manifests)? {
        return Some(YoutubeMusic::Missing);
    }
    let rows = configurations?.as_array()?;
    if rows.iter().any(|row| row["domain"] != DOMAIN || !row["enabled"].is_boolean()) {
        return None;
    }
    Some(if rows.is_empty() {
        YoutubeMusic::SetupRequired
    } else if rows.iter().any(|row| row["enabled"] == true) {
        YoutubeMusic::Offline
    } else {
        YoutubeMusic::Disabled
    })
}

pub(super) fn is_podcast_uri(uri: &str) -> bool {
    uri.split_once("://").is_some_and(|(provider, path)| {
        !matches!(provider, "http" | "https" | "file") && opaque(provider) && path.split_once('/').is_some_and(|(kind, id)| {
            matches!(kind, "podcast" | "podcast_episode") && !id.is_empty()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_stays_with_the_selected_installation() {
        for (entry, device, host) in [
            ("river", "player-27", "app-one.example"),
            ("hill", "player-46", "app-two.example"),
        ] {
            let entity = json!({"platform":"music_assistant","config_entry_id":entry,"device_id":device});
            let devices = json!([{"id":device,"config_entries":[entry],
                "configuration_url":format!("http://{host}:8094/#/settings/editplayer/demo")}]);
            assert_eq!(registered_host(&entity, &devices, entry).as_deref(), Some(host));
            assert_eq!(registered_host(&entity, &devices, "another-entry"), None);
        }
    }

    #[test]
    fn missing_provider_requires_a_verified_inventory() {
        let missing = json!([{"domain":"builtin"}]);
        let present = json!([{"domain":"builtin"},{"domain":DOMAIN}]);
        assert_eq!(classify(&json!([]), None), None);
        assert_eq!(classify(&missing, None), Some(YoutubeMusic::Missing));
        assert_eq!(classify(&present, None), None);
        assert_eq!(classify(&present, Some(&json!([]))), Some(YoutubeMusic::SetupRequired));
        for (enabled, expected) in [(false, YoutubeMusic::Disabled), (true, YoutubeMusic::Offline)] {
            assert_eq!(classify(&present, Some(&json!([{"domain":DOMAIN,"enabled":enabled}]))), Some(expected));
        }
    }
}
