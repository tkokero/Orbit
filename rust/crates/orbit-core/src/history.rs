//! Compatibility with Orbit's retained session history and completed local sessions.
use chrono::{Datelike, Local, TimeZone};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};

const DAY: f64 = 86_400_000.0;
const MAX_SAFE: u64 = 9_007_199_254_740_991;
pub fn now_millis() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}
pub fn local_day(time: f64) -> Option<i64> {
    if !time.is_finite() || time.abs() > 8_640_000_000_000_000.0 {
        return None;
    }
    Local
        .timestamp_millis_opt(time as i64)
        .single()
        .map(|d| i64::from(d.date_naive().num_days_from_ce()))
}
fn num(row: &Value, key: &str) -> f64 {
    row[key].as_f64().unwrap()
}
fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap()
}
fn safe_integer(value: &Value) -> Option<u64> {
    let n = value.as_f64()?;
    (n.is_finite() && n >= 0.0 && n.fract() == 0.0 && n <= MAX_SAFE as f64).then_some(n as u64)
}
fn key_valid(key: &Value) -> bool {
    key.as_str().is_some_and(|s| {
        s.encode_utf16().count() <= 350 && (s.starts_with("launch:") || s.starts_with("session:"))
    })
}
fn normalize(row: &Value, now: f64) -> Option<Value> {
    let (id, game, title) = (
        row["id"].as_str()?,
        row["gameId"].as_str()?,
        row["title"].as_str()?,
    );
    let (start, end) = (row["startedAt"].as_f64()?, row["endedAt"].as_f64()?);
    if title.encode_utf16().count() > 300
        || !start.is_finite()
        || !end.is_finite()
        || end < start
        || end > now + 60_000.0
    {
        return None;
    }
    // Preserve field order and number representations for existing revision hashes.
    let mut result = json!({"id":id,"gameId":game,"title":title,"startedAt":row["startedAt"],"endedAt":row["endedAt"]});
    if row["launchAt"]
        .as_f64()
        .is_some_and(|n| n >= 0.0 && n <= start)
    {
        result["launchAt"] = row["launchAt"].clone();
    }
    if let Some(spans) = row["intervals"].as_array() {
        let mut previous = f64::NEG_INFINITY;
        if spans.len() <= 128
            && spans.iter().all(|span| {
                let Some(v) = span.as_array().filter(|v| v.len() == 2) else {
                    return false;
                };
                let (Some(a), Some(b)) = (v[0].as_f64(), v[1].as_f64()) else {
                    return false;
                };
                let valid = a.is_finite()
                    && b.is_finite()
                    && a >= start
                    && b >= a
                    && b <= end
                    && a >= previous;
                previous = b;
                valid
            })
        {
            result["intervals"] = row["intervals"].clone();
        }
    }
    if let Some(keys) = row["playKeys"].as_array() {
        let unique: HashSet<_> = keys.iter().filter_map(Value::as_str).collect();
        if !keys.is_empty()
            && keys.len() <= 1000
            && unique.len() == keys.len()
            && keys.iter().all(key_valid)
        {
            result["playKeys"] = row["playKeys"].clone();
        }
    }
    if row["corrected"] == true {
        result["corrected"] = json!(true);
    }
    Some(result)
}
fn spans(row: &Value) -> Vec<(f64, f64)> {
    row["intervals"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| (s[0].as_f64().unwrap(), s[1].as_f64().unwrap()))
                .collect()
        })
        .unwrap_or_else(|| vec![(num(row, "startedAt"), num(row, "endedAt"))])
}
fn duration(row: &Value, from: f64, to: f64) -> f64 {
    spans(row)
        .iter()
        .map(|(a, b)| (b.min(to) - a.max(from)).max(0.0) / 1000.0)
        .sum()
}
fn play_keys(row: &Value) -> Vec<String> {
    if let Some(keys) = row["playKeys"].as_array() {
        return keys
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
    }
    vec![if let Some(launch) = row["launchAt"].as_f64() {
        format!("launch:{launch}")
    } else {
        format!("session:{:x}", Sha256::digest(text(row, "id").as_bytes()))
    }]
}
#[derive(Clone, Default)]
pub struct History {
    pub(crate) rows: Vec<Value>,
    counts: HashMap<String, u64>,
}

/// A continuously observed interval from one verified process identity.
#[derive(Clone, Debug)]
pub struct ObservedSpan {
    pub game: String,
    pub title: String,
    pub pid: u32,
    pub creation: u64,
    pub launch_at: f64,
    pub start: f64,
    pub end: f64,
}

impl History {
    pub(crate) fn checkpoint(
        data: &mut Value,
        observed: &[ObservedSpan],
        now: f64,
    ) -> Result<Option<Self>, String> {
        Self::read(data, now)?;
        let mut changed = false;
        for span in observed {
            if span.game.is_empty()
                || span.game.encode_utf16().count() > 300
                || !span.start.is_finite()
                || !span.end.is_finite()
                || span.end <= span.start
                || span.start < 0.0
                || span.end > now + 60_000.0
                || !span.launch_at.is_finite()
                || span.launch_at > span.start
            {
                continue;
            }
            let identity = format!("{}:{}:{}", span.game, span.pid, span.creation);
            let id = format!(
                "rust-observed-{:x}",
                Sha256::digest(format!("{identity}:{}", span.start).as_bytes())
            );
            let play_key = format!("session:{:x}", Sha256::digest(identity.as_bytes()));
            let rows = data["sessions"].as_array_mut().unwrap();
            if let Some(row) = rows.iter_mut().find(|row| row["id"] == id) {
                if row["corrected"] != true
                    && row["endedAt"].as_f64().is_some_and(|end| span.end > end)
                {
                    row["endedAt"] = json!(span.end);
                    changed = true;
                }
                continue;
            }
            let counted = rows.iter().any(|row| {
                row["gameId"] == span.game
                    && row["playKeys"]
                        .as_array()
                        .is_some_and(|keys| keys.iter().any(|key| key == &play_key))
            });
            let title: String = span.title.chars().take(150).collect();
            rows.push(json!({
                "id":id,"gameId":span.game,"title":title,"startedAt":span.start,"endedAt":span.end,
                "launchAt":span.launch_at,"playKeys":[play_key]
            }));
            changed = true;
            if !counted
                && let Some(counts) = data.get_mut("playCounts").and_then(Value::as_array_mut)
            {
                if let Some(saved) = counts.iter_mut().find(|saved| saved["gameId"] == span.game) {
                    let recent = saved["recent"].as_array().unwrap();
                    if !recent.iter().any(|entry| entry == &play_key) {
                        saved["count"] =
                            json!((safe_integer(&saved["count"]).unwrap() + 1).min(MAX_SAFE));
                        let recent = saved["recent"].as_array_mut().unwrap();
                        recent.push(json!(play_key));
                        if recent.len() > 16 {
                            recent.remove(0);
                        }
                    }
                } else {
                    counts.push(json!({"gameId":span.game,"count":1,"recent":[play_key]}));
                }
            }
        }
        if changed {
            Self::read(data, now).map(Some)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn append(
        data: &mut Value,
        game: &str,
        title: &str,
        pid: u32,
        start: f64,
        end: f64,
    ) -> Result<Option<Self>, String> {
        Self::read(data, end)?;
        if end <= start || game.is_empty() || game.encode_utf16().count() > 300 {
            return Ok(None);
        }
        let id = format!("rust-{pid}-{start}-{:x}", Sha256::digest(game.as_bytes()));
        let title: String = title.chars().take(150).collect();
        let row = json!({"id":id,"gameId":game,"title":title,"startedAt":start,"endedAt":end});
        let key = play_keys(&row).remove(0);
        let rows = data["sessions"].as_array_mut().unwrap();
        if rows.iter().any(|saved| saved["id"] == row["id"]) {
            return Ok(None);
        }
        rows.push(row);
        if let Some(counts) = data.get_mut("playCounts").and_then(Value::as_array_mut) {
            if let Some(saved) = counts.iter_mut().find(|saved| saved["gameId"] == game) {
                let recent = saved["recent"].as_array().unwrap();
                if !recent.iter().any(|entry| entry == &key) {
                    saved["count"] =
                        json!((safe_integer(&saved["count"]).unwrap() + 1).min(MAX_SAFE));
                    let recent = saved["recent"].as_array_mut().unwrap();
                    recent.push(json!(key));
                    if recent.len() > 16 {
                        recent.remove(0);
                    }
                }
            } else {
                counts.push(json!({"gameId":game,"count":1,"recent":[key]}));
            }
        }
        Self::read(data, end).map(Some)
    }

    pub fn read(data: &Value, now: f64) -> Result<Self, String> {
        let input = data["sessions"]
            .as_array()
            .ok_or("Invalid session history. Original data was kept.")?;
        if data["version"] != 1 || input.len() > 100_000 || !now.is_finite() {
            return Err("Invalid session history. Original data was kept.".into());
        }
        let mut rows: Vec<_> = input.iter().filter_map(|r| normalize(r, now)).collect();
        let mut counts = HashMap::new();
        if let Some(saved) = data.get("playCounts") {
            let saved = saved
                .as_array()
                .filter(|v| v.len() <= 100_000)
                .ok_or("Invalid recorded play totals.")?;
            for row in saved {
                let game = row["gameId"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 300)
                    .ok_or("Invalid recorded play totals.")?;
                let count = safe_integer(&row["count"]).ok_or("Invalid recorded play totals.")?;
                let keys = row["recent"]
                    .as_array()
                    .ok_or("Invalid recorded play totals.")?;
                let unique: HashSet<_> = keys.iter().filter_map(Value::as_str).collect();
                if counts.contains_key(game)
                    || keys.len() > 16
                    || keys.len() as u64 > count
                    || unique.len() != keys.len()
                    || !keys.iter().all(key_valid)
                {
                    return Err("Invalid recorded play totals.".into());
                }
                counts.insert(game.to_owned(), count);
            }
        } else {
            let mut seen = HashSet::new();
            for row in &rows {
                for key in play_keys(row) {
                    let id = text(row, "gameId");
                    if seen.insert((id.to_owned(), key)) {
                        let n = counts.entry(id.to_owned()).or_insert(0u64);
                        *n = (*n + 1).min(MAX_SAFE);
                    }
                }
            }
        }
        rows.retain(|r| num(r, "endedAt") >= now - 180.0 * DAY);
        if rows.len() > 1000 {
            rows.drain(..rows.len() - 1000);
        }
        Ok(Self { rows, counts })
    }
    pub fn has_game(&self, id: &str) -> bool {
        self.rows.iter().any(|r| r["gameId"] == id)
    }
    pub fn count(&self) -> usize {
        self.rows.len()
    }
    pub fn clear(&mut self) {
        self.rows.clear();
        self.counts.clear();
    }
    pub fn summary(&self, game: Option<&str>, now: f64) -> Value {
        self.summary_with_day(game, now, local_day)
    }
    pub fn summary_with_day(
        &self,
        game: Option<&str>,
        now: f64,
        day: impl Fn(f64) -> Option<i64>,
    ) -> Value {
        let days: BTreeSet<_> = self
            .rows
            .iter()
            .filter(|r| game.is_none_or(|id| r["gameId"] == id))
            .filter_map(|r| {
                let time = r["launchAt"]
                    .as_f64()
                    .unwrap_or_else(|| num(r, "startedAt"));
                (time >= now - 180.0 * DAY && time <= now)
                    .then(|| day(time))
                    .flatten()
            })
            .collect();
        let (mut run, mut best, mut previous) = (0, 0, None);
        for d in days {
            run = if previous == Some(d - 1) { run + 1 } else { 1 };
            best = best.max(run);
            previous = Some(d);
        }
        let current = if day(now).is_some_and(|today| previous.is_some_and(|d| d >= today - 1)) {
            run
        } else {
            0
        };
        let count = if let Some(id) = game {
            self.counts
                .get(id)
                .copied()
                .map(Value::from)
                .unwrap_or_else(|| {
                    if self.counts.len() >= 100_000 {
                        Value::Null
                    } else {
                        json!(0)
                    }
                })
        } else {
            json!(
                self.counts
                    .values()
                    .fold(0u64, |n, v| n.saturating_add(*v).min(MAX_SAFE))
            )
        };
        json!({"streaks":{"current":current,"best":best},"timesPlayed":count})
    }
    pub fn snapshot(&self, game: Option<&str>, now: f64) -> Value {
        self.snapshot_with_day(game, now, local_day)
    }
    pub fn snapshot_with_day(
        &self,
        game: Option<&str>,
        now: f64,
        day: impl Fn(f64) -> Option<i64>,
    ) -> Value {
        let mut source: Vec<_> = self
            .rows
            .iter()
            .filter(|r| game.is_none_or(|id| r["gameId"] == id))
            .collect();
        source.sort_by(|a, b| num(a, "startedAt").total_cmp(&num(b, "startedAt")));
        let mut grouped: Vec<Vec<Value>> = Vec::new();
        let mut positions = HashMap::new();
        for r in source {
            let id = text(r, "gameId").to_owned();
            let pos = *positions.entry(id).or_insert_with(|| {
                grouped.push(Vec::new());
                grouped.len() - 1
            });
            let list = &mut grouped[pos];
            if let Some(previous) = list
                .last_mut()
                .filter(|p| num(r, "startedAt") - num(p, "endedAt") <= 120_000.0)
            {
                if num(r, "endedAt") > num(previous, "endedAt") {
                    previous["endedAt"] = r["endedAt"].clone();
                }
                previous["sourceIds"]
                    .as_array_mut()
                    .unwrap()
                    .push(r["id"].clone());
                previous["id"] = r["id"].clone();
                previous["corrected"] =
                    json!(previous["corrected"] == true || r["corrected"] == true);
                let mut all = spans(previous);
                all.extend(spans(r));
                all.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut merged: Vec<(f64, f64)> = Vec::new();
                for (a, b) in all {
                    if let Some(last) = merged.last_mut().filter(|s| a <= s.1) {
                        last.1 = last.1.max(b);
                    } else {
                        merged.push((a, b));
                    }
                }
                previous["intervals"] = json!(merged);
            } else {
                let mut part = r.clone();
                part["sourceIds"] = json!([r["id"]]);
                part["intervals"] = json!(spans(r));
                part["running"] = json!(false);
                list.push(part);
            }
        }
        let mut rows: Vec<_> = grouped.into_iter().flatten().collect();
        rows.sort_by(|a, b| {
            num(a, "endedAt")
                .total_cmp(&num(b, "endedAt"))
                .then_with(|| num(a, "startedAt").total_cmp(&num(b, "startedAt")))
        });
        let mut totals: Vec<Value> = Vec::new();
        let mut indexes = HashMap::new();
        let mut week = 0.0;
        let mut total = 0.0;
        for row in &rows {
            total += duration(row, f64::NEG_INFINITY, f64::INFINITY);
            let n = duration(row, now - 7.0 * DAY, now);
            week += n;
            if n > 0.0 {
                let id = text(row, "gameId").to_owned();
                let index = *indexes.entry(id.clone()).or_insert_with(|| {
                    totals.push(json!({"id":id,"title":row["title"],"seconds":0}));
                    totals.len() - 1
                });
                totals[index]["seconds"] = json!(totals[index]["seconds"].as_f64().unwrap() + n);
            }
        }
        totals.sort_by(|a, b| num(b, "seconds").total_cmp(&num(a, "seconds")));
        let sessions: Vec<_> = rows
            .into_iter()
            .rev()
            .take(100)
            .map(|mut row| {
                let ids: HashSet<_> = row["sourceIds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                let mut originals: Vec<_> = self
                    .rows
                    .iter()
                    .filter(|r| ids.contains(text(r, "id")))
                    .collect();
                originals.sort_by(|a, b| text(a, "id").cmp(text(b, "id")));
                row["revision"] = json!(format!(
                    "{:x}",
                    Sha256::digest(serde_json::to_vec(&originals).unwrap())
                ));
                row["seconds"] = json!(duration(&row, f64::NEG_INFINITY, f64::INFINITY));
                row
            })
            .collect();
        let mut result = self.summary_with_day(game, now, day);
        result["enabled"] = json!(true);
        result["undo"] = Value::Null;
        result["weekSeconds"] = json!(week);
        result["totalSeconds"] = json!(total);
        result["games"] = json!(totals);
        result["sessions"] = json!(sessions);
        result["retentionDays"] = json!(180);
        result
    }
}

#[cfg(test)]
mod completed_session_tests {
    use super::*;
    #[test]
    fn first_completed_session_does_not_create_invalid_null_play_counts() {
        let mut data = json!({"version":1,"sessions":[]});
        let end = now_millis();
        let history = History::append(&mut data, "first", "Example", 8, end - 1000.0, end)
            .unwrap()
            .unwrap();
        assert!(data.get("playCounts").is_none());
        assert_eq!(history.summary(Some("first"), end)["timesPlayed"], 1);
        assert!(History::read(&data, end).is_ok());
    }

    #[test]
    fn appending_counts_a_session_once_and_preserves_other_activity_fields() {
        let mut history = json!({
            "version":1,"sessions":[],
            "playCounts":[{"gameId":"local:game","count":10,"recent":[]}],
            "customField":{"keep":true}
        });
        let end = 1_790_000_060_000.0;
        let start = end - 60_000.0;
        let next = History::append(&mut history, "local:game", "Example", 42, start, end)
            .unwrap()
            .unwrap();
        assert_eq!(next.count(), 1);
        assert_eq!(history["playCounts"][0]["count"], 11);
        assert_eq!(history["customField"]["keep"], true);
        assert!(
            History::append(&mut history, "local:game", "Example", 42, start, end)
                .unwrap()
                .is_none()
        );
    }
}
