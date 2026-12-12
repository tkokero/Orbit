//! Read-only Downloads snapshot from discovered manifest progress and saved history.
use serde_json::{Value, json};
use std::collections::HashSet;

const HISTORY_AGE_MS: f64 = 14.0 * 86_400_000.0;
const HISTORY_LIMIT: usize = 50;
const RATE_AGE_MS: f64 = 90_000.0;

fn transfer_rate(progress: &Value, checked_at: f64) -> f64 {
    if !matches!(progress["phase"].as_str(), Some("Download" | "Installing")) {
        return 0.0;
    }
    let recent = progress["sampledAt"].as_f64().is_some_and(|sample| {
        let age = checked_at - sample;
        (0.0..RATE_AGE_MS).contains(&age)
    });
    if recent {
        progress["bytesPerSecond"]
            .as_f64()
            .filter(|rate| *rate > 0.0)
            .unwrap_or(0.0)
    } else {
        0.0
    }
}

pub fn snapshot(games: &[Value], saved_history: &Value, checked_at: f64) -> Value {
    let mut visible = HashSet::new();
    let mut items = Vec::new();
    let mut rate = 0.0;
    for game in games.iter().filter(|game| game["hidden"] != true) {
        let (Some(id), Some(title)) = (game["id"].as_str(), game["title"].as_str()) else {
            continue;
        };
        visible.insert(id);
        let hero = game["hero"].as_str().filter(|image| !image.is_empty());
        for version in game["versions"].as_array().into_iter().flatten() {
            let (Some(version_id), Some(source)) =
                (version["id"].as_str(), version["source"].as_str())
            else {
                continue;
            };
            let progress = &version["installationProgress"];
            if progress["phase"].as_str().is_none_or(str::is_empty) {
                continue;
            }
            rate += transfer_rate(progress, checked_at);
            let mut row = json!({
                "id":id, "versionId":version_id, "title":title, "source":source,
                "appId":version["appId"], "hero":hero, "progress":progress
            });
            if let Some(dest) = [progress, version, game]
                .into_iter()
                .zip(["destination", "location", "location"])
                .find_map(|(record, key)| record[key].as_str().filter(|path| !path.is_empty()))
            {
                row["destination"] = json!(dest);
            }
            items.push(row);
        }
    }
    let history: Vec<_> = saved_history
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row["id"].as_str()?;
            let title = row["title"].as_str()?;
            let at = row["at"].as_f64()?;
            let age = checked_at - at;
            (0.0..HISTORY_AGE_MS)
                .contains(&age)
                .then_some((id, title, at, row["source"].as_str()))
        })
        .take(HISTORY_LIMIT)
        .filter(|(id, _, _, _)| visible.contains(id))
        .map(|(id, title, at, source)| json!({"id":id,"title":title,"source":source,"at":at}))
        .collect();
    json!({
        "items":items,"history":history,"rate":if rate.is_finite() { rate } else { 0.0 },
        "checkedAt":checked_at,"native":[]
    })
}

const TRACKER_MAX_TRANSFERS: usize = 32;
const GRAPH_HISTORY_LIMIT: usize = 60;
const STALL_MS: u64 = 8_000;

#[derive(Clone, Debug)]
struct SamplePoint {
    t: u64,
    net_bps: Option<u64>,
    disk_bps: Option<u64>,
    paused: bool,
}

#[derive(Clone, Debug)]
struct TransferTelemetry {
    started_at_ms: u64,
    active_ms: u64,
    last_tick_ms: u64,
    last_progress_ms: u64,
    last_done: u64,
    peak_net_bps: u64,
    peak_disk_bps: u64,
    rate_sum_bps: f64,
    rate_samples: u64,
    history: std::collections::VecDeque<SamplePoint>,
}

/// Bounded in-memory telemetry tracker for real observed download rates and recent activity graphs.
#[derive(Default)]
pub struct DownloadTelemetryTracker {
    transfers: std::collections::HashMap<String, TransferTelemetry>,
    aggregate_history: std::collections::VecDeque<SamplePoint>,
    last_aggregate_sample_ms: u64,
}

impl DownloadTelemetryTracker {
    pub fn record_and_enrich(&mut self, snap: &mut Value, now_ms: f64) {
        let now = if now_ms.is_finite() && now_ms > 0.0 {
            now_ms as u64
        } else {
            0
        };
        let mut active_ids = std::collections::HashSet::new();
        let mut total_net: Option<u64> = None;
        let mut total_disk: Option<u64> = None;
        let mut any_paused = false;

        if let Some(items) = snap.get_mut("items").and_then(Value::as_array_mut) {
            for item in items.iter_mut() {
                let id = item["versionId"]
                    .as_str()
                    .or_else(|| item["id"].as_str())
                    .unwrap_or("")
                    .to_owned();
                if id.is_empty() {
                    continue;
                }
                active_ids.insert(id.clone());

                let p = &item["progress"];
                let phase = p["phase"].as_str().unwrap_or("");
                let paused = p["paused"].as_bool().unwrap_or_else(|| phase.starts_with("Paused"));
                let queued = p["queued"].as_bool().unwrap_or_else(|| phase.starts_with("Queued") || phase.starts_with("Scheduled"));
                let moving = !paused && !queued && p["active"].as_bool().unwrap_or(phase == "Download" || phase == "Downloading");
                any_paused |= paused;

                let done = p["done"].as_u64().or_else(|| p["downloadedBytes"].as_u64()).unwrap_or(0);
                let net_opt = p["bytesPerSecond"].as_f64().filter(|v| v.is_finite() && *v >= 0.0).map(|v| v.round() as u64);
                let disk_opt = p["diskBytesPerSecond"].as_f64().filter(|v| v.is_finite() && *v >= 0.0).map(|v| v.round() as u64);

                let entry = self.update_transfer(&id, now, moving, paused, done, net_opt, disk_opt);
                if moving {
                    if let Some(n) = net_opt {
                        total_net = Some(total_net.unwrap_or(0).saturating_add(n));
                    }
                    if let Some(d) = disk_opt {
                        total_disk = Some(total_disk.unwrap_or(0).saturating_add(d));
                    }
                }
                Self::apply_entry_to_progress(item.get_mut("progress"), entry, moving, paused, queued, now, net_opt, disk_opt);
            }
        }

        if let Some(native) = snap.get_mut("native").and_then(Value::as_array_mut) {
            for row in native.iter_mut() {
                let Some(id) = row["id"].as_str().map(str::to_owned) else {
                    continue;
                };
                active_ids.insert(id.clone());
                let phase = row["phase"].as_str().unwrap_or("");
                let moving = phase == "Download" || phase == "Downloading";
                let paused = phase == "Paused";
                let done = row["done"].as_u64().unwrap_or(0);
                let net_opt = row["bytesPerSecond"].as_u64();
                let disk_opt = row["diskBytesPerSecond"].as_u64();
                let entry = self.update_transfer(&id, now, moving, paused, done, net_opt, disk_opt);
                if moving {
                    if let Some(n) = net_opt {
                        total_net = Some(total_net.unwrap_or(0).saturating_add(n));
                    }
                    if let Some(d) = disk_opt {
                        total_disk = Some(total_disk.unwrap_or(0).saturating_add(d));
                    }
                }
                let avg_bps = Self::average_bps(entry);
                row["peakBytesPerSecond"] = row["peakBytesPerSecond"].as_u64().map(|v| json!(v.max(entry.peak_net_bps))).unwrap_or_else(|| json!(entry.peak_net_bps));
                if let Some(avg) = avg_bps {
                    row["averageBytesPerSecond"] = row["averageBytesPerSecond"].as_u64().map(|v| json!(v)).unwrap_or_else(|| json!(avg));
                }
                row["elapsedSeconds"] = row["elapsedSeconds"].as_u64().map(|v| json!(v)).unwrap_or_else(|| json!(entry.active_ms / 1000));
                row["startedAt"] = json!(entry.started_at_ms);
                row["samples"] = Self::samples_json(&entry.history);
            }
        }

        self.transfers.retain(|k, _| active_ids.contains(k));
        while self.transfers.len() > TRACKER_MAX_TRANSFERS {
            if let Some(oldest) = self.transfers.iter().min_by_key(|(_, v)| v.last_tick_ms).map(|(k, _)| k.clone()) {
                self.transfers.remove(&oldest);
            } else {
                break;
            }
        }

        if now > 0 && now.saturating_sub(self.last_aggregate_sample_ms) >= 900 && (!active_ids.is_empty() || !self.aggregate_history.is_empty()) {
            self.last_aggregate_sample_ms = now;
            if self.aggregate_history.len() >= GRAPH_HISTORY_LIMIT {
                self.aggregate_history.pop_front();
            }
            self.aggregate_history.push_back(SamplePoint {
                t: now,
                net_bps: total_net,
                disk_bps: total_disk,
                paused: total_net.is_none() && any_paused,
            });
        }
        snap["activityHistory"] = Self::samples_json(&self.aggregate_history);
    }

    fn update_transfer(
        &mut self,
        id: &str,
        now: u64,
        moving: bool,
        paused: bool,
        done: u64,
        net_bps: Option<u64>,
        disk_bps: Option<u64>,
    ) -> &TransferTelemetry {
        let entry = self.transfers.entry(id.to_owned()).or_insert_with(|| TransferTelemetry {
            started_at_ms: now,
            active_ms: 0,
            last_tick_ms: now,
            last_progress_ms: now,
            last_done: done,
            peak_net_bps: 0,
            peak_disk_bps: 0,
            rate_sum_bps: 0.0,
            rate_samples: 0,
            history: std::collections::VecDeque::with_capacity(GRAPH_HISTORY_LIMIT),
        });

        let dt = now.saturating_sub(entry.last_tick_ms);
        if moving && dt > 0 && dt <= 30_000 {
            entry.active_ms = entry.active_ms.saturating_add(dt);
        }
        if done > entry.last_done || net_bps.is_some_and(|n| n > 0) || disk_bps.is_some_and(|d| d > 0) {
            entry.last_progress_ms = now;
        }
        entry.last_done = done.max(entry.last_done);
        entry.last_tick_ms = now;

        if moving {
            if let Some(n) = net_bps {
                entry.peak_net_bps = entry.peak_net_bps.max(n);
                entry.rate_sum_bps += n as f64;
                entry.rate_samples += 1;
            }
            if let Some(d) = disk_bps {
                entry.peak_disk_bps = entry.peak_disk_bps.max(d);
            }
        }

        let should_push = entry.history.back().is_none_or(|last| now.saturating_sub(last.t) >= 900);
        if should_push && (moving || paused) {
            if entry.history.len() >= GRAPH_HISTORY_LIMIT {
                entry.history.pop_front();
            }
            entry.history.push_back(SamplePoint {
                t: now,
                net_bps: if moving { net_bps } else { Some(0) },
                disk_bps: if moving { disk_bps } else { Some(0) },
                paused,
            });
        }
        entry
    }

    fn average_bps(entry: &TransferTelemetry) -> Option<u64> {
        if entry.rate_samples > 0 {
            Some((entry.rate_sum_bps / entry.rate_samples as f64).round() as u64)
        } else {
            None
        }
    }

    fn samples_json(history: &std::collections::VecDeque<SamplePoint>) -> Value {
        Value::Array(
            history
                .iter()
                .map(|s| {
                    json!({
                        "t": s.t,
                        "netBps": s.net_bps,
                        "diskBps": s.disk_bps,
                        "paused": s.paused,
                    })
                })
                .collect(),
        )
    }

    fn apply_entry_to_progress(
        progress: Option<&mut Value>,
        entry: &TransferTelemetry,
        moving: bool,
        paused: bool,
        queued: bool,
        now: u64,
        net_opt: Option<u64>,
        disk_opt: Option<u64>,
    ) {
        let Some(p) = progress.and_then(Value::as_object_mut) else {
            return;
        };
        if entry.peak_net_bps > 0 {
            p.insert("peakBytesPerSecond".into(), json!(entry.peak_net_bps));
        }
        if entry.peak_disk_bps > 0 {
            p.insert("peakDiskBytesPerSecond".into(), json!(entry.peak_disk_bps));
        }
        if let Some(avg) = Self::average_bps(entry) {
            p.insert("averageBytesPerSecond".into(), json!(avg));
        }
        if entry.active_ms >= 1000 {
            p.insert("elapsedSeconds".into(), json!(entry.active_ms / 1000));
        }
        p.insert("startedAt".into(), json!(entry.started_at_ms));
        p.insert("samples".into(), Self::samples_json(&entry.history));

        let stalled = moving
            && now.saturating_sub(entry.last_progress_ms) >= STALL_MS
            && net_opt.unwrap_or(0) == 0
            && disk_opt.unwrap_or(0) == 0;
        if stalled && !paused && !queued {
            p.insert("stalled".into(), json!(true));
            p.insert("stage".into(), json!("stalled"));
            p.insert("stageLabel".into(), json!("Download stalled · No data received recently"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_each_visible_copy_and_indeterminate_epic_progress() {
        let steam = json!({"phase":"Download","done":45,"total":100,"percent":45});
        let epic = json!({"phase":"Installing in Epic Games","percent":null});
        let games = [
            json!({"id":"game","title":"Fixture","hero":"https://example.invalid/art.jpg","versions":[
                {"id":"steam:42","source":"Steam","appId":"42","installationProgress":steam},
                {"id":"epic:Fixture","source":"Epic Games","appId":"Fixture","installationProgress":epic},
                {"id":"other-copy","source":"Other","installationProgress":null}
            ]}),
            json!({"id":"hidden","title":"Hidden fixture","hidden":true,"versions":[
                {"id":"steam:91","source":"Steam","installationProgress":{"phase":"Download"}}
            ]}),
        ];
        let data = snapshot(&games, &Value::Null, 1_000_000.0);
        assert_eq!(
            data["items"],
            json!([
                {"id":"game","versionId":"steam:42","title":"Fixture","source":"Steam","appId":"42",
                    "hero":"https://example.invalid/art.jpg","progress":steam},
                {"id":"game","versionId":"epic:Fixture","title":"Fixture","source":"Epic Games","appId":"Fixture",
                    "hero":"https://example.invalid/art.jpg","progress":epic},
            ])
        );
        assert_eq!(data["rate"].as_f64(), Some(0.0));
        assert_eq!(data["native"], json!([]));
    }

    #[test]
    fn aggregate_uses_only_fresh_samples_from_active_manifest_rows() {
        let games = [json!({"id":"fixture","title":"Fixture","versions":[
            {"id":"fresh","source":"Steam","installationProgress":{"phase":"Download","sampledAt":950_000,"bytesPerSecond":450.25}},
            {"id":"staging","source":"Steam","installationProgress":{"phase":"Installing","sampledAt":1_000_000,"bytesPerSecond":13}},
            {"id":"paused","source":"Steam","installationProgress":{"phase":"Paused · Download","sampledAt":999_000,"bytesPerSecond":23}},
            {"id":"stale","source":"Steam","installationProgress":{"phase":"Download","sampledAt":910_000,"bytesPerSecond":11}},
            {"id":"missing","source":"Steam","installationProgress":{"phase":"Download","bytesPerSecond":5}},
            {"id":"future","source":"Steam","installationProgress":{"phase":"Download","sampledAt":1_000_001,"bytesPerSecond":120}},
            {"id":"bad","source":"Steam","installationProgress":true}
        ]})];
        let data = snapshot(&games, &Value::Null, 1_000_000.0);
        assert_eq!(data["items"].as_array().unwrap().len(), 6);
        assert_eq!(data["rate"].as_f64(), Some(463.25));
        assert_eq!(data["checkedAt"].as_f64(), Some(1_000_000.0));
    }

    #[test]
    fn history_keeps_only_saved_recent_visible_records_and_never_infers_completions() {
        let now = 2_000_000_000.0;
        let games = [
            json!({"id":"visible","title":"Visible"}),
            json!({"id":"hidden","title":"Hidden","hidden":true}),
        ];
        let history = json!([
            {"id":"visible","title":"Retained","source":"Steam","at":now,"internal":"omit"},
            {"id":"visible","title":"Old","source":"Steam","at":now-HISTORY_AGE_MS},
            {"id":"visible","title":"Future","source":"Steam","at":now+1.0},
            {"id":"hidden","title":"Hidden","source":"Steam","at":now},
            {"id":"unknown","title":"Removed","source":"Steam","at":now},
            {"id":"visible","title":"Invalid","source":"Steam","at":"yesterday"},
        ]);
        let data = snapshot(&games, &history, now);
        assert_eq!(
            data["history"],
            json!([{"id":"visible","title":"Retained","source":"Steam","at":now}])
        );
        assert_eq!(data["items"], json!([]));
        let many = Value::Array(
            (0..55)
                .map(|n| {
                    json!({
                        "id":"visible","title":"Fixture","source":"Steam","at":now-f64::from(n)
                    })
                })
                .collect(),
        );
        assert_eq!(
            snapshot(&games, &many, now)["history"]
                .as_array()
                .unwrap()
                .len(),
            50
        );
    }

    #[test]
    fn tracker_records_peak_average_elapsed_and_bounded_samples() {
        let mut tracker = DownloadTelemetryTracker::default();
        let mut snap = json!({
            "items": [{
                "id": "game",
                "versionId": "steam:42",
                "source": "Steam",
                "progress": {
                    "phase": "Download",
                    "active": true,
                    "done": 1_000_000u64,
                    "total": 10_000_000u64,
                    "bytesPerSecond": 5_000_000u64,
                    "diskBytesPerSecond": 8_000_000u64,
                }
            }]
        });
        tracker.record_and_enrich(&mut snap, 10_000.0);
        for step in 1..=70u64 {
            let t = 10_000.0 + (step as f64) * 1000.0;
            snap["items"][0]["progress"]["done"] = json!(1_000_000 + step * 100_000);
            snap["items"][0]["progress"]["bytesPerSecond"] =
                json!(if step == 5 { 12_000_000u64 } else { 4_000_000u64 });
            snap["items"][0]["progress"]["diskBytesPerSecond"] = json!(6_000_000u64);
            tracker.record_and_enrich(&mut snap, t);
        }
        let p = &snap["items"][0]["progress"];
        assert_eq!(p["peakBytesPerSecond"], 12_000_000);
        assert_eq!(p["peakDiskBytesPerSecond"], 8_000_000);
        assert_eq!(p["elapsedSeconds"], 70);
        assert!(p["averageBytesPerSecond"].as_u64().unwrap() > 4_000_000);
        assert_eq!(p["samples"].as_array().unwrap().len(), GRAPH_HISTORY_LIMIT);
        assert_eq!(snap["activityHistory"].as_array().unwrap().len(), GRAPH_HISTORY_LIMIT);
        assert!(p.get("stalled").is_none());
    }

    #[test]
    fn tracker_detects_stall_and_preserves_paused_elapsed() {
        let mut tracker = DownloadTelemetryTracker::default();
        let mut snap = json!({
            "items": [{
                "id": "game",
                "versionId": "steam:99",
                "source": "Steam",
                "progress": {
                    "phase": "Download",
                    "active": true,
                    "done": 500u64,
                    "total": 5000u64,
                    "bytesPerSecond": 1000u64,
                }
            }]
        });
        tracker.record_and_enrich(&mut snap, 1000.0);
        snap["items"][0]["progress"]["paused"] = json!(true);
        snap["items"][0]["progress"]["active"] = json!(false);
        snap["items"][0]["progress"]["phase"] = json!("Paused · Download");
        snap["items"][0]["progress"]["bytesPerSecond"] = json!(0);
        tracker.record_and_enrich(&mut snap, 6000.0);
        assert!(snap["items"][0]["progress"].get("elapsedSeconds").is_none());
        assert!(snap["items"][0]["progress"].get("stalled").is_none());

        snap["items"][0]["progress"]["paused"] = json!(false);
        snap["items"][0]["progress"]["active"] = json!(true);
        snap["items"][0]["progress"]["phase"] = json!("Download");
        snap["items"][0]["progress"]["bytesPerSecond"] = json!(0);
        tracker.record_and_enrich(&mut snap, 10_000.0);
        assert_eq!(snap["items"][0]["progress"]["stalled"], true);
        assert_eq!(snap["items"][0]["progress"]["stage"], "stalled");
    }
}
