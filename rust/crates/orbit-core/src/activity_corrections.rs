//! Reviewed, atomic changes to local Activity. Platform playtime stays separate.
use crate::{
    history::History,
    profile::{Profile, read_json, replace_json},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
};

const DAY: f64 = 86_400_000.0;
const LIMIT: u64 = 16 * 1024 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);
#[derive(Default)]
pub struct Corrections {
    staged: VecDeque<(String, Value, f64)>,
}
struct Plan {
    before: Vec<Value>,
    after: Vec<Value>,
    next: Value,
    scope: Option<String>,
}
fn token(now: f64) -> String {
    let hash = format!(
        "{:x}",
        Sha256::digest(format!(
            "{now}-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ))
    );
    format!(
        "{}-{}-{}-{}-{}",
        &hash[..8],
        &hash[8..12],
        &hash[12..16],
        &hash[16..20],
        &hash[20..32]
    )
}
fn load(p: &Profile) -> Result<Value, String> {
    read_json(
        &p.root,
        "activity-history.json",
        LIMIT,
        json!({"version":1,"sessions":[]}),
    )
}
fn revision(rows: &[Value]) -> String {
    let mut rows: Vec<_> = rows.iter().collect();
    rows.sort_by_key(|r| r["id"].as_str().unwrap_or(""));
    format!("{:x}", Sha256::digest(serde_json::to_vec(&rows).unwrap()))
}
fn keys(row: &Value) -> BTreeSet<String> {
    if let Some(keys) = row["playKeys"].as_array() {
        return keys
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
    }
    let key = if let Some(launch) = row["launchAt"].as_f64() {
        format!("launch:{launch}")
    } else {
        format!(
            "session:{:x}",
            Sha256::digest(row["id"].as_str().unwrap_or("").as_bytes())
        )
    };
    BTreeSet::from([key])
}
fn grouped_keys(rows: &[Value]) -> BTreeMap<String, BTreeSet<String>> {
    let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        result
            .entry(row["gameId"].as_str().unwrap_or("").into())
            .or_default()
            .extend(keys(row));
    }
    result
}
fn spans(row: &Value) -> Vec<(f64, f64)> {
    row["intervals"]
        .as_array()
        .map(|v| {
            v.iter()
                .map(|s| (s[0].as_f64().unwrap(), s[1].as_f64().unwrap()))
                .collect()
        })
        .unwrap_or_else(|| {
            vec![(
                row["startedAt"].as_f64().unwrap(),
                row["endedAt"].as_f64().unwrap(),
            )]
        })
}
fn union(mut spans: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut result: Vec<(f64, f64)> = vec![];
    for (a, b) in spans {
        if let Some(last) = result.last_mut().filter(|last| a <= last.1) {
            last.1 = last.1.max(b);
        } else {
            result.push((a, b));
        }
    }
    result
}
fn seconds(rows: &[Value]) -> f64 {
    let mut by_game: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    for row in rows {
        by_game
            .entry(row["gameId"].as_str().unwrap().into())
            .or_default()
            .extend(spans(row));
    }
    by_game
        .into_values()
        .flat_map(union)
        .map(|(a, b)| (b - a) / 1000.0)
        .sum()
}
fn reconcile(data: &mut Value, was: &[Value], now: &[Value], history: &History) {
    if !data["playCounts"].is_array() {
        data["playCounts"] = json!(
            grouped_keys(&history.rows)
                .into_iter()
                .map(|(game, keys)| {
                    let recent: Vec<_> = keys.iter().rev().take(16).cloned().collect();
                    json!({"gameId":game,"count":keys.len(),"recent":recent})
                })
                .collect::<Vec<_>>()
        );
    }
    let old = grouped_keys(was);
    let next = grouped_keys(now);
    for row in data["playCounts"].as_array_mut().unwrap() {
        let id = row["gameId"].as_str().unwrap();
        let empty = BTreeSet::new();
        let old = old.get(id).unwrap_or(&empty);
        let next = next.get(id).unwrap_or(&empty);
        let count = (row["count"].as_u64().unwrap() as i64 + next.len() as i64 - old.len() as i64)
            .clamp(0, 9_007_199_254_740_991) as u64;
        let mut recent: Vec<_> = row["recent"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|key| {
                let key = key.as_str().unwrap();
                !old.contains(key) || next.contains(key)
            })
            .cloned()
            .collect();
        for key in next.difference(old) {
            recent.retain(|v| v != key);
            recent.push(json!(key));
        }
        let keep = (count as usize).min(16);
        if recent.len() > keep {
            recent.drain(..recent.len() - keep);
        }
        row["count"] = json!(count);
        row["recent"] = json!(recent);
    }
}
fn plan(p: &Profile, input: &Value, now: f64) -> Result<Plan, String> {
    let targets = input["targets"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 100)
        .ok_or("Choose up to 100 recorded sessions.")?;
    let action = input["action"]
        .as_str()
        .filter(|a| matches!(*a, "edit" | "merge" | "remove"))
        .ok_or("Choose a session action.")?;
    let mut ids = BTreeSet::new();
    let mut before = vec![];
    for target in targets {
        let wanted = target["ids"]
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= 1000)
            .ok_or("Refresh Activity and select the sessions again.")?;
        let mut selected = vec![];
        for value in wanted {
            let id = value.as_str().ok_or("Choose a recorded session.")?;
            if !ids.insert(id.to_string()) || ids.len() > 1000 {
                return Err("Choose each session once, up to 1000 recordings.".into());
            }
            selected.push(
                p.history
                    .rows
                    .iter()
                    .find(|r| r["id"] == id)
                    .ok_or("These sessions changed. Refresh Activity and try again.")?
                    .clone(),
            );
        }
        if target["revision"] != revision(&selected) {
            return Err("These sessions changed. Refresh Activity and try again.".into());
        }
        before.extend(selected);
    }
    before.sort_by(|a, b| {
        a["startedAt"]
            .as_f64()
            .unwrap()
            .total_cmp(&b["startedAt"].as_f64().unwrap())
    });
    let games: BTreeSet<_> = before
        .iter()
        .map(|r| r["gameId"].as_str().unwrap())
        .collect();
    let scope = (games.len() == 1).then(|| before[0]["gameId"].as_str().unwrap().to_owned());
    let mut after = vec![];
    if action == "edit" {
        if targets.len() != 1 || scope.is_none() {
            return Err("Edit one session at a time.".into());
        }
        let start = input["startedAt"].as_f64().ok_or("Choose a valid start.")?;
        let end = input["endedAt"].as_f64().ok_or("Choose a valid end.")?;
        if start < 0.0
            || end <= start
            || end > now
            || end < now - 180.0 * DAY
            || end - start > 180.0 * DAY
            || start.fract() != 0.0
            || end.fract() != 0.0
        {
            return Err(
                "Choose a start before the end, within retained history and no later than now."
                    .into(),
            );
        }
        let keys: BTreeSet<_> = before.iter().flat_map(keys).collect();
        after.push(json!({"id":before[0]["id"],"gameId":before[0]["gameId"],"title":before[0]["title"],"startedAt":start,"endedAt":end,"launchAt":start,"playKeys":keys,"corrected":true}));
    } else if action == "merge" {
        if targets.len() < 2 || scope.is_none() {
            return Err("Select at least two sessions of the same game to merge.".into());
        }
        let spans = union(before.iter().flat_map(spans).collect());
        if spans.len() > 128 {
            return Err("Merge fewer sessions at once.".into());
        }
        let launch = before
            .iter()
            .map(|r| {
                r["launchAt"]
                    .as_f64()
                    .unwrap_or(r["startedAt"].as_f64().unwrap())
            })
            .reduce(f64::min)
            .unwrap();
        let key = keys(&before[0]).into_iter().next().unwrap();
        after.push(json!({"id":before[0]["id"],"gameId":before[0]["gameId"],"title":before[0]["title"],"startedAt":spans[0].0,"endedAt":spans.last().unwrap().1,"launchAt":launch,"intervals":spans,"playKeys":[key],"corrected":true}));
    }
    if serde_json::to_vec(&json!({"before":before,"after":after}))
        .unwrap()
        .len()
        > 2 * 1024 * 1024
    {
        return Err("Choose fewer sessions to keep recovery available.".into());
    }
    let mut next = load(p)?;
    let rows = next["sessions"].as_array_mut().unwrap();
    rows.retain(|r| !ids.contains(r["id"].as_str().unwrap_or("")));
    rows.extend(after.iter().cloned());
    reconcile(&mut next, &before, &after, &p.history);
    History::read(&next, now)?;
    Ok(Plan {
        before,
        after,
        next,
        scope,
    })
}
fn save(p: &mut Profile, data: Value, now: f64) -> Result<(), String> {
    let history = History::read(&data, now)?;
    if serde_json::to_vec(&data).map_err(|e| e.to_string())?.len() as u64 > LIMIT {
        return Err("Activity history has reached its storage limit.".into());
    }
    replace_json(&p.root, "activity-history.json", &data)?;
    p.history = history;
    Ok(())
}
fn recovery(data: &Value, now: f64) -> Option<&Value> {
    let r = &data["correctionRecovery"];
    let created = r["createdAt"].as_f64()?;
    let expiry = r["expiresAt"].as_f64()?;
    let token = r["token"].as_str()?;
    if r["version"] != 1
        || token.len() != 36
        || !token.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        || created < 0.0
        || created > now + 60_000.0
        || expiry != created + 7.0 * DAY
        || expiry <= now
    {
        return None;
    }
    let before = r["before"].as_array()?;
    let after = r["after"].as_array()?;
    if before.is_empty()
        || before.len() > 1000
        || after.len() > 1
        || serde_json::to_vec(r).ok()?.len() > 2 * 1024 * 1024
    {
        return None;
    }
    for rows in [before, after] {
        let h = History::read(&json!({"version":1,"sessions":rows}), now).ok()?;
        if h.rows.len() != rows.len()
            || h.rows
                .iter()
                .map(|r| r["id"].as_str())
                .collect::<BTreeSet<_>>()
                .len()
                != rows.len()
        {
            return None;
        }
        if h.rows.iter().any(|r| {
            r["id"].as_str().is_none_or(|v| v.len() > 300)
                || r["gameId"].as_str().is_none_or(|v| v.len() > 300)
        }) {
            return None;
        }
    }
    Some(r)
}
pub fn undo_info(p: &Profile, now: f64) -> Value {
    load(p).ok().and_then(|data|recovery(&data,now).map(|r|json!({"token":r["token"],"label":"Undo session change","expiresAt":r["expiresAt"]}))).unwrap_or(Value::Null)
}
impl Corrections {
    pub fn touches_active(
        &self,
        p: &Profile,
        method: &str,
        input: &Value,
        active: &BTreeSet<String>,
        now: f64,
    ) -> bool {
        if active.is_empty() {
            return false;
        }
        let request = if method == "history:apply" {
            self.staged
                .iter()
                .find(|(token, _, _)| input == token)
                .map(|(_, input, _)| input)
        } else {
            Some(input)
        };
        if method == "history:undo" {
            return load(p)
                .ok()
                .and_then(|data| {
                    recovery(&data, now).map(|r| {
                        r["before"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .chain(r["after"].as_array().into_iter().flatten())
                            .any(|r| r["id"].as_str().is_some_and(|id| active.contains(id)))
                    })
                })
                .unwrap_or(false);
        }
        request.is_some_and(|request| {
            request["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|t| t["ids"].as_array().into_iter().flatten())
                .any(|id| id.as_str().is_some_and(|id| active.contains(id)))
        })
    }
    pub fn review(&mut self, p: &Profile, input: Value, now: f64) -> Result<Value, String> {
        let plan = plan(p, &input, now)?;
        let after = History::read(&plan.next, now)?;
        let before_summary = p.history.summary(plan.scope.as_deref(), now);
        let after_summary = after.summary(plan.scope.as_deref(), now);
        self.staged.retain(|(_, _, expiry)| *expiry > now);
        if self.staged.len() >= 4 {
            self.staged.pop_front();
        }
        let token = token(now);
        self.staged
            .push_back((token.clone(), input.clone(), now + 300_000.0));
        Ok(
            json!({"token":token,"action":input["action"],"count":input["targets"].as_array().unwrap().len(),"title":if plan.scope.is_some(){plan.before[0]["title"].clone()}else{json!("Selected games")},
            "startedAt":plan.after.first().unwrap_or(&plan.before[0])["startedAt"],"endedAt":plan.after.first().map(|r|r["endedAt"].as_f64().unwrap()).unwrap_or_else(||plan.before.iter().map(|r|r["endedAt"].as_f64().unwrap()).reduce(f64::max).unwrap()),
            "secondsBefore":seconds(&plan.before),"secondsAfter":seconds(&plan.after),"timesPlayedBefore":before_summary["timesPlayed"],"timesPlayedAfter":after_summary["timesPlayed"],"streaksBefore":before_summary["streaks"],"streaksAfter":after_summary["streaks"],"showStreaks":p.library["settings"]["launchStreaks"]!=false,"gapsExcluded":input["action"]=="merge"}),
        )
    }
    pub fn apply(&mut self, p: &mut Profile, selected: &str, now: f64) -> Result<Value, String> {
        let input = self
            .staged
            .iter()
            .find(|(token, _, expiry)| token == selected && *expiry > now)
            .ok_or("This review expired. Review the change again.")?
            .1
            .clone();
        let mut plan = plan(p, &input, now)?;
        plan.next["correctionRecovery"] = json!({"version":1,"token":token(now),"before":plan.before,"after":plan.after,"createdAt":now,"expiresAt":now+7.0*DAY});
        save(p, plan.next, now)?;
        self.staged.clear();
        Ok(json!({"action":input["action"],"undo":undo_info(p,now)}))
    }
    pub fn undo(&mut self, p: &mut Profile, selected: &str, now: f64) -> Result<Value, String> {
        let mut data = load(p)?;
        let r = recovery(&data, now)
            .filter(|r| r["token"] == selected)
            .ok_or("This change can no longer be undone.")?
            .clone();
        let before = r["before"].as_array().unwrap();
        let after = r["after"].as_array().unwrap();
        let ids: BTreeSet<_> = before
            .iter()
            .chain(after)
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        let current: Vec<_> = p
            .history
            .rows
            .iter()
            .filter(|r| ids.contains(r["id"].as_str().unwrap()))
            .cloned()
            .collect();
        if revision(&current) != revision(after) {
            return Err("These sessions changed. Undo would overwrite newer history.".into());
        }
        if p.history.rows.len() - current.len() + before.len() > 1000 {
            return Err("Restoring would exceed retained history.".into());
        }
        let rows = data["sessions"].as_array_mut().unwrap();
        rows.retain(|r| !ids.contains(r["id"].as_str().unwrap_or("")));
        rows.extend(before.iter().cloned());
        reconcile(&mut data, after, before, &p.history);
        data.as_object_mut().unwrap().remove("correctionRecovery");
        save(p, data, now)?;
        self.staged.clear();
        Ok(json!(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(Profile);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "orbit-corrections-{}",
                token(crate::history::now_millis())
            ));
            std::fs::create_dir(&path).unwrap();
            let mut profile = Profile::open(&path).unwrap();
            let now = crate::history::now_millis().floor();
            let data = json!({"version":1,"sessions":[
                {"id":"one","gameId":"game","title":"Example","startedAt":now-1_000_000.0,"endedAt":now-900_000.0},
                {"id":"two","gameId":"game","title":"Example","startedAt":now-600_000.0,"endedAt":now-500_000.0},
                {"id":"other","gameId":"other","title":"Other","startedAt":now-400_000.0,"endedAt":now-300_000.0}],
                "playCounts":[{"gameId":"game","count":30,"recent":[]},{"gameId":"other","count":10,"recent":[]}],"custom":"preserved"});
            save(&mut profile, data, now).unwrap();
            Self(profile)
        }
        fn input(&self, action: &str, ids: &[&str]) -> Value {
            let targets: Vec<_> = ids
                .iter()
                .map(|id| {
                    let row = self
                        .0
                        .history
                        .rows
                        .iter()
                        .find(|r| r["id"] == *id)
                        .unwrap()
                        .clone();
                    json!({"ids":[id],"revision":revision(&[row])})
                })
                .collect();
            json!({"action":action,"targets":targets})
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.root);
        }
    }
    #[test]
    fn active_recordings_are_guarded_without_blocking_unrelated_history() {
        let f = Fixture::new();
        let now = crate::history::now_millis().floor();
        let mut c = Corrections::default();
        let active = BTreeSet::from(["one".to_string()]);
        let selected = f.input("remove", &["one"]);
        assert!(c.touches_active(&f.0, "history:review", &selected, &active, now));
        assert!(!c.touches_active(
            &f.0,
            "history:review",
            &f.input("remove", &["other"]),
            &active,
            now
        ));
        let review = c.review(&f.0, selected, now).unwrap();
        assert!(c.touches_active(&f.0, "history:apply", &review["token"], &active, now));
    }
    #[test]
    fn merge_excludes_gaps_preserves_lifetime_counts_and_undo_survives_restart() {
        let mut f = Fixture::new();
        let now = crate::history::now_millis().floor();
        let mut c = Corrections::default();
        let review = c
            .review(&f.0, f.input("merge", &["one", "two"]), now)
            .unwrap();
        assert_eq!(review["secondsAfter"], 200.0);
        assert_eq!(review["timesPlayedAfter"], 29);
        let applied = c
            .apply(&mut f.0, review["token"].as_str().unwrap(), now)
            .unwrap();
        let undo = applied["undo"]["token"].as_str().unwrap().to_string();
        let mut reopened = Profile::open(&f.0.root).unwrap();
        assert_eq!(undo_info(&reopened, now)["token"], undo);
        assert_eq!(load(&reopened).unwrap()["custom"], "preserved");
        c.undo(&mut reopened, &undo, now).unwrap();
        assert_eq!(reopened.history.count(), 3);
        assert_eq!(
            reopened.history.summary(Some("game"), now)["timesPlayed"],
            30
        );
    }
    #[test]
    fn stale_reviews_and_invalid_edit_times_leave_files_unchanged() {
        let mut f = Fixture::new();
        let now = crate::history::now_millis().floor();
        let mut c = Corrections::default();
        let mut input = f.input("edit", &["one"]);
        input["startedAt"] = json!(now);
        input["endedAt"] = json!(now - 1.0);
        assert!(c.review(&f.0, input, now).is_err());
        let review = c.review(&f.0, f.input("remove", &["one"]), now).unwrap();
        let mut data = load(&f.0).unwrap();
        data["sessions"][0]["endedAt"] = json!(now - 800_000.0);
        save(&mut f.0, data.clone(), now).unwrap();
        assert!(
            c.apply(&mut f.0, review["token"].as_str().unwrap(), now)
                .is_err()
        );
        assert_eq!(load(&f.0).unwrap(), data);
    }
    #[test]
    fn remove_undo_keeps_new_unrelated_sessions_and_expires() {
        let mut f = Fixture::new();
        let now = crate::history::now_millis().floor();
        let mut c = Corrections::default();
        let review = c.review(&f.0, f.input("remove", &["one"]), now).unwrap();
        let result = c
            .apply(&mut f.0, review["token"].as_str().unwrap(), now)
            .unwrap();
        assert_eq!(f.0.history.summary(Some("game"), now)["timesPlayed"], 29);
        let key = result["undo"]["token"].as_str().unwrap();
        assert!(undo_info(&f.0, now + 8.0 * DAY).is_null());
        f.0.record_completed_session("third", "New", 789, now - 1000.0, now)
            .unwrap();
        c.undo(&mut f.0, key, now).unwrap();
        assert_eq!(f.0.history.count(), 4);
        assert!(undo_info(&f.0, now).is_null());
    }
}
