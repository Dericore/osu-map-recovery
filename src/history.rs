use crate::{
    control::Control,
    model::{Emit, Event, Inventory, Mapset, PlayedMap},
};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

pub fn profile_key(input: &str) -> Result<String> {
    let input = input.trim();
    if input.is_empty() {
        bail!("Enter an osu! profile link, user ID, or username.")
    }
    if input.contains("://") {
        let url = url::Url::parse(input)?;
        if url.scheme() != "https" || url.host_str() != Some("osu.ppy.sh") {
            bail!("Use a profile link from https://osu.ppy.sh/users/…")
        }
        let segments: Vec<_> = url
            .path_segments()
            .context("Invalid profile link")?
            .collect();
        if segments.first() != Some(&"users") || segments.get(1).is_none_or(|s| s.is_empty()) {
            bail!("Use an osu! /users/ profile link.")
        }
        return Ok(segments[1].to_owned());
    }
    let mut url = url::Url::parse("https://osu.ppy.sh/users/")?;
    let key = if input.chars().all(|c| c.is_ascii_digit()) {
        input.to_owned()
    } else {
        format!("@{input}")
    };
    url.path_segments_mut().unwrap().pop_if_empty().push(&key);
    Ok(url.path_segments().unwrap().next_back().unwrap().to_owned())
}

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!(
            "OsuMapRecovery/",
            env!("CARGO_PKG_VERSION"),
            " (desktop recovery utility)"
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45))
        .pool_max_idle_per_host(5)
        .build()?)
}

async fn get(client: &reqwest::Client, url: &str, control: &Control) -> Result<String> {
    for attempt in 0..4 {
        let response = control.interruptible(0, client.get(url).send()).await??;
        let status = response.status();
        if (status.as_u16() == 429 || status.is_server_error()) && attempt < 3 {
            let delay = response
                .headers()
                .get("retry-after")
                .and_then(|s| s.to_str().ok())
                .and_then(|s| s.parse().ok())
                .unwrap_or(5 + attempt * 5);
            control.delay(0, Duration::from_secs(delay)).await?;
            continue;
        }
        let response = response.error_for_status()?;
        if response
            .content_length()
            .is_some_and(|n| n > 16 * 1024 * 1024)
        {
            bail!("Profile response is too large.")
        }
        return Ok(control.interruptible(0, response.text()).await??);
    }
    unreachable!()
}

pub async fn collect(input: &str, control: &Control, emit: &Emit) -> Result<Inventory> {
    let client = client()?;
    let key = profile_key(input)?;
    emit(Event::Status("Reading public osu! profile…".into()));
    let html = get(&client, &format!("https://osu.ppy.sh/users/{key}"), control).await?;
    let json = html
        .split("data-initial-data=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .context("osu! did not return profile data. Check the profile or try again later.")?;
    let data: Value = serde_json::from_str(&html_escape::decode_html_entities(json))?;
    let user = &data["user"];
    let id = user["id"].as_u64().context("Profile ID missing")?;
    let username = user["username"]
        .as_str()
        .unwrap_or("osu! player")
        .to_owned();
    let mut sets = BTreeMap::<u64, Mapset>::new();
    let mut maps = BTreeSet::<u64>::new();
    let mut difficulties = BTreeMap::<u64, PlayedMap>::new();
    let mut warnings = vec![];
    let mut paths = vec![(
        format!("users/{id}/beatmapsets/most_played"),
        String::new(),
        true,
    )];
    for mode in ["osu", "taiko", "fruits", "mania"] {
        for legacy in [0, 1] {
            for kind in ["best", "firsts", "pinned", "recent"] {
                paths.push((
                    format!("users/{id}/scores/{kind}"),
                    format!("&mode={mode}&legacy_only={legacy}&include_fails=1"),
                    false,
                ));
            }
        }
    }
    let source_count = paths.len();
    for (source_index, (path, extra, required)) in paths.into_iter().enumerate() {
        let mut offset = 0;
        let mut seen = BTreeSet::new();
        loop {
            control.check(0)?;
            emit(Event::Status(format!(
                "Building list: {} mapsets · {} maps — source {}/{} ({})",
                sets.len(),
                maps.len(),
                source_index + 1,
                source_count,
                if required {
                    "play history"
                } else {
                    "stable / lazer cross-check"
                }
            )));
            let url = format!("https://osu.ppy.sh/{path}?limit=100&offset={offset}{extra}");
            let result = async {
                let value: Value = serde_json::from_str(&get(&client, &url, control).await?)?;
                value
                    .as_array()
                    .cloned()
                    .context("osu! returned an unexpected list response.")
            }
            .await;
            let items = match result {
                Ok(items) => items,
                Err(e) => {
                    control.check(0)?;
                    if required {
                        return Err(e);
                    }
                    warnings.push(format!("{path}{extra}: {e}"));
                    break;
                }
            };
            if items.is_empty() {
                break;
            }
            let signature: Vec<_> = items
                .iter()
                .map(|v| v["id"].as_u64().or(v["beatmap_id"].as_u64()))
                .collect();
            if !seen.insert(signature) {
                bail!("osu! repeated a page; retry the list build.")
            }
            for item in &items {
                let beatmap = &item["beatmap"];
                let set = &item["beatmapset"];
                let Some(bid) = beatmap["id"].as_u64().or(item["beatmap_id"].as_u64()) else {
                    continue;
                };
                let Some(sid) = set["id"]
                    .as_u64()
                    .or(beatmap["beatmapset_id"].as_u64())
                    .filter(|n| *n > 0)
                else {
                    warnings.push(format!("Map {bid} has no downloadable mapset."));
                    continue;
                };
                maps.insert(bid);
                record_difficulty(&mut difficulties, item, bid, sid, required);
                let row = sets.entry(sid).or_insert_with(|| Mapset {
                    id: sid,
                    artist: set["artist"].as_str().unwrap_or("").into(),
                    title: set["title"].as_str().unwrap_or("").into(),
                    creator: set["creator"].as_str().unwrap_or("").into(),
                    ..Default::default()
                });
                if !row.beatmap_ids.contains(&bid) {
                    row.beatmap_ids.push(bid);
                }
                if required {
                    row.playcount += item["count"].as_u64().unwrap_or(0);
                }
            }
            offset += items.len();
            if path.ends_with("/recent") && offset >= 100 {
                break;
            }
            control.delay(0, Duration::from_millis(1100)).await?;
        }
        control.delay(0, Duration::from_millis(1100)).await?;
    }
    let mut sets: Vec<_> = sets.into_values().collect();
    sets.sort_by_key(|s| std::cmp::Reverse(s.playcount));
    Ok(Inventory {
        user_id: id,
        username,
        map_count: maps.len(),
        sets,
        difficulties: difficulties.into_values().collect(),
        warnings,
    })
}

fn record_difficulty(
    maps: &mut BTreeMap<u64, PlayedMap>,
    item: &Value,
    id: u64,
    set: u64,
    most_played: bool,
) {
    let map = maps.entry(id).or_insert_with(|| PlayedMap {
        id,
        set,
        ..Default::default()
    });
    let beatmap = &item["beatmap"];
    for (target, value) in [
        (&mut map.artist, &item["beatmapset"]["artist"]),
        (&mut map.title, &item["beatmapset"]["title"]),
        (&mut map.difficulty, &beatmap["version"]),
        (&mut map.mode, &beatmap["mode"]),
    ] {
        if target.is_empty() {
            *target = value.as_str().unwrap_or("").into();
        }
    }
    if map.mode.is_empty() {
        map.mode = beatmap["mode_int"]
            .as_u64()
            .and_then(|n| ["osu", "taiko", "fruits", "mania"].get(n as usize))
            .unwrap_or(&"")
            .to_string();
    }
    if most_played {
        map.plays = item["count"].as_u64();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn difficulty_counts_are_not_summed_across_score_views() {
        let mut maps = BTreeMap::new();
        let played = serde_json::json!({"count": 12, "beatmap": {"id": 1, "version": "Hard", "mode": "mania"}, "beatmapset": {"id": 9, "artist": "Artist", "title": "Title"}});
        record_difficulty(&mut maps, &played, 1, 9, true);
        record_difficulty(&mut maps, &played, 1, 9, true);
        record_difficulty(
            &mut maps,
            &serde_json::json!({"count": 99, "beatmap": {"id": 1}}),
            1,
            9,
            false,
        );
        assert_eq!(maps[&1].plays, Some(12));
        assert_eq!(maps[&1].difficulty, "Hard");
        assert_eq!(maps[&1].mode, "mania");
        record_difficulty(
            &mut maps,
            &serde_json::json!({"beatmap": {"mode_int": 0}}),
            2,
            9,
            false,
        );
        assert_eq!(maps[&2].plays, None);
        assert_eq!(maps[&2].mode, "osu");
    }

    #[test]
    fn older_lists_load_without_fabricating_difficulty_counts() {
        let inv: Inventory =
            serde_json::from_str(r#"{"user_id":1,"username":"Test","map_count":1,"sets":[]}"#)
                .unwrap();
        assert!(inv.difficulties.is_empty());
    }
    #[test]
    fn profile_validation() {
        assert_eq!(
            profile_key("https://osu.ppy.sh/users/123456/osu").unwrap(),
            "123456"
        );
        assert!(profile_key("https://example.com/users/1").is_err());
        assert!(profile_key("").is_err());
        assert_eq!(profile_key("123456").unwrap(), "123456");
    }
}
