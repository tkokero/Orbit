use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct BulkChange {
    pub id: String,
    pub field: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Debug)]
pub struct UndoEntry {
    pub at: f64,
    pub changes: Vec<BulkChange>,
}

#[derive(Default)]
pub struct BulkLibrary {
    pub undo: HashMap<String, UndoEntry>,
    order: Vec<String>,
    counter: u64,
}

impl BulkLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prune(&mut self, now: f64) {
        let expired: Vec<String> = self
            .undo
            .iter()
            .filter(|(_, entry)| now - entry.at > 300_000.0)
            .map(|(k, _)| k.clone())
            .collect();
        for k in expired {
            self.undo.remove(&k);
            self.order.retain(|id| id != &k);
        }
        while self.undo.len() > 5 {
            if let Some(oldest) = self.order.first().cloned() {
                self.undo.remove(&oldest);
                self.order.remove(0);
            } else {
                break;
            }
        }
    }

    pub fn plan(
        &self,
        input: &Value,
        games: &[Value],
        collections: &[String],
        prefs: &Value,
    ) -> Result<Vec<BulkChange>, String> {
        let ids_raw = input["ids"]
            .as_array()
            .ok_or("Select library entries first.")?;
        if ids_raw.is_empty() || ids_raw.len() > 30_000 {
            return Err("Select library entries first.".into());
        }
        let mut ids = Vec::new();
        for item in ids_raw {
            let s = item.as_str().ok_or("Select library entries first.")?;
            if !ids.contains(&s.to_string()) {
                ids.push(s.to_string());
            }
        }
        let known: HashSet<&str> = games.iter().filter_map(|g| g["id"].as_str()).collect();
        if ids.iter().any(|id| !known.contains(id.as_str())) {
            return Err(
                "Some selected entries are no longer available. Refresh the library.".into(),
            );
        }

        let action = input["action"].as_str().ok_or("Unknown bulk action.")?;
        let (field, value) = match action {
            "favorite" | "hidden" => {
                if !input["value"].is_boolean() {
                    return Err("Choose an on or off value.".into());
                }
                (action.to_string(), input["value"].clone())
            }
            "collection-add" | "collection-remove" => {
                let name = input["value"]
                    .as_str()
                    .ok_or("Choose an existing collection.")?;
                if !collections.iter().any(|c| c == name) {
                    return Err("Choose an existing collection.".into());
                }
                ("collections".to_string(), json!(name))
            }
            "tag-add" | "tag-remove" => {
                let tag_raw = input["value"].as_str().ok_or("Enter a tag.")?;
                let validated = crate::profile::validate_tags(&json!([tag_raw]))?;
                if validated.is_empty() {
                    return Err("Enter a tag.".into());
                }
                ("tags".to_string(), json!(validated[0]))
            }
            _ => return Err("Unknown bulk action.".into()),
        };

        let mut changes = Vec::new();
        for id in ids {
            let before = prefs[&id][&field].clone();
            let after = if field == "collections" || field == "tags" {
                let current: Vec<String> = before
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                let target_str = value.as_str().unwrap();
                let next_list: Vec<String> = if action.ends_with("-add") {
                    let mut list = current.clone();
                    if !list.iter().any(|item| item == target_str) {
                        list.push(target_str.to_string());
                    }
                    list
                } else {
                    current
                        .into_iter()
                        .filter(|item| item != target_str)
                        .collect()
                };
                json!(next_list)
            } else {
                value.clone()
            };

            let before_is_none = before.is_null();
            let unchanged = if field == "favorite" || field == "hidden" {
                let before_bool = before.as_bool().unwrap_or(false);
                let after_bool = after.as_bool().unwrap_or(false);
                before_bool == after_bool
            } else if before_is_none {
                after.as_array().is_some_and(|arr| arr.is_empty())
            } else {
                before == after
            };

            if !unchanged {
                changes.push(BulkChange {
                    id,
                    field: field.clone(),
                    before,
                    after,
                });
            }
        }

        Ok(changes)
    }

    pub fn update(
        &mut self,
        input: &Value,
        games: &[Value],
        collections: &[String],
        prefs: &mut Value,
        now: f64,
    ) -> Result<(usize, Option<String>), String> {
        let changes = self.plan(input, games, collections, prefs)?;
        if changes.is_empty() {
            return Ok((0, None));
        }

        let prefs_obj = prefs
            .as_object_mut()
            .ok_or("Invalid library preferences.")?;
        for change in &changes {
            let game_pref = prefs_obj.entry(&change.id).or_insert(json!({}));
            if let Some(obj) = game_pref.as_object_mut() {
                obj.insert(change.field.clone(), change.after.clone());
            }
        }

        self.counter += 1;
        let token = format!("{}-{:08x}", now as u64, self.counter);
        self.undo.insert(
            token.clone(),
            UndoEntry {
                at: now,
                changes: changes.clone(),
            },
        );
        self.order.push(token.clone());
        self.prune(now);

        Ok((changes.len(), Some(token)))
    }

    pub fn restore(
        &mut self,
        token: &str,
        games: &[Value],
        collections: &[String],
        prefs: &mut Value,
        now: f64,
    ) -> Result<usize, String> {
        self.prune(now);
        let entry = self
            .undo
            .get(token)
            .ok_or("Undo expired. Changes can still be edited from the library.")?
            .clone();

        let known: HashSet<&str> = games.iter().filter_map(|g| g["id"].as_str()).collect();
        for row in &entry.changes {
            if !known.contains(row.id.as_str()) {
                return Err(
                    "These entries changed after the bulk action. Undo is unavailable.".into(),
                );
            }
            let current = &prefs[&row.id][&row.field];
            if current != &row.after {
                return Err(
                    "These entries changed after the bulk action. Undo is unavailable.".into(),
                );
            }
            if row.field == "collections" {
                if let Some(before_arr) = row.before.as_array() {
                    for c in before_arr {
                        if let Some(name) = c.as_str() {
                            if !collections.iter().any(|col| col == name) {
                                return Err("A collection used by this action was removed.".into());
                            }
                        }
                    }
                }
            }
        }

        let prefs_obj = prefs
            .as_object_mut()
            .ok_or("Invalid library preferences.")?;
        for row in &entry.changes {
            if let Some(game_pref) = prefs_obj.get_mut(&row.id).and_then(Value::as_object_mut) {
                if row.before.is_null() {
                    game_pref.remove(&row.field);
                } else {
                    game_pref.insert(row.field.clone(), row.before.clone());
                }
            }
        }

        self.undo.remove(token);
        self.order.retain(|id| id != token);

        Ok(entry.changes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fixture() -> (Vec<Value>, Vec<String>, Value) {
        let games = vec![
            json!({"id": "game-a", "title": "Game A"}),
            json!({"id": "game-b", "title": "Game B"}),
            json!({"id": "game-c", "title": "Game C"}),
        ];
        let collections = vec!["Weekend".into(), "Co-op".into()];
        let prefs = json!({
            "game-a": {
                "favorite": true,
                "tags": ["VR"],
                "collections": ["Weekend"],
                "notes": "Keep me"
            },
            "game-b": {
                "tags": ["Co-op"]
            }
        });
        (games, collections, prefs)
    }

    #[test]
    fn bulk_actions_and_undo_restore_changed_fields() {
        let (games, collections, mut prefs) = test_fixture();
        let mut bulk = BulkLibrary::new();

        // Favorite games b and c
        let input = json!({
            "ids": ["game-b", "game-c", "game-c"],
            "action": "favorite",
            "value": true
        });
        let (count, token) = bulk
            .update(&input, &games, &collections, &mut prefs, 1000.0)
            .unwrap();
        assert_eq!(count, 2);
        let token = token.unwrap();
        assert_eq!(prefs["game-b"]["favorite"], true);
        assert_eq!(prefs["game-c"]["favorite"], true);

        // Modify an unrelated field on game-b
        prefs["game-b"]["notes"] = json!("Later note");

        // Undo
        let restored = bulk
            .restore(&token, &games, &collections, &mut prefs, 2000.0)
            .unwrap();
        assert_eq!(restored, 2);
        assert!(prefs["game-b"].get("favorite").is_none());
        assert_eq!(prefs["game-b"]["notes"], "Later note");
        assert_eq!(prefs["game-a"]["tags"], json!(["VR"]));
    }

    #[test]
    fn bulk_tags_and_collections_add_and_remove() {
        let (games, collections, mut prefs) = test_fixture();
        let mut bulk = BulkLibrary::new();

        // Tag add Co-op to game-a and game-b
        let (count, token) = bulk
            .update(
                &json!({"ids": ["game-a", "game-b"], "action": "tag-add", "value": "Co-op"}),
                &games,
                &collections,
                &mut prefs,
                1000.0,
            )
            .unwrap();
        assert_eq!(count, 1); // game-b already had Co-op
        assert_eq!(prefs["game-a"]["tags"], json!(["VR", "Co-op"]));

        bulk.restore(&token.unwrap(), &games, &collections, &mut prefs, 2000.0)
            .unwrap();
        assert_eq!(prefs["game-a"]["tags"], json!(["VR"]));

        // Collection add
        let (count, token) = bulk.update(
            &json!({"ids": ["game-a", "game-b"], "action": "collection-add", "value": "Weekend"}),
            &games,
            &collections,
            &mut prefs,
            3000.0,
        ).unwrap();
        assert_eq!(count, 1);
        bulk.restore(&token.unwrap(), &games, &collections, &mut prefs, 4000.0)
            .unwrap();
        assert!(prefs["game-b"].get("collections").is_none());

        // Collection remove
        let (count, token) = bulk
            .update(
                &json!({"ids": ["game-a"], "action": "collection-remove", "value": "Weekend"}),
                &games,
                &collections,
                &mut prefs,
                5000.0,
            )
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(prefs["game-a"]["collections"], json!([]));
        bulk.restore(&token.unwrap(), &games, &collections, &mut prefs, 6000.0)
            .unwrap();
        assert_eq!(prefs["game-a"]["collections"], json!(["Weekend"]));
    }

    #[test]
    fn undo_fails_if_entries_changed_or_collection_removed() {
        let (games, mut collections, mut prefs) = test_fixture();
        let mut bulk = BulkLibrary::new();

        let (_count, token) = bulk
            .update(
                &json!({"ids": ["game-a", "game-b"], "action": "hidden", "value": true}),
                &games,
                &collections,
                &mut prefs,
                1000.0,
            )
            .unwrap();
        let token = token.unwrap();

        // Intervening change on game-b hidden
        prefs["game-b"]["hidden"] = json!(false);
        let err = bulk
            .restore(&token, &games, &collections, &mut prefs, 2000.0)
            .unwrap_err();
        assert!(err.contains("These entries changed after the bulk action"));

        // Test collection removed
        let (_count, token2) = bulk
            .update(
                &json!({"ids": ["game-a"], "action": "collection-remove", "value": "Weekend"}),
                &games,
                &collections,
                &mut prefs,
                3000.0,
            )
            .unwrap();
        let token2 = token2.unwrap();
        collections.clear(); // Weekend is gone
        let err2 = bulk
            .restore(&token2, &games, &collections, &mut prefs, 4000.0)
            .unwrap_err();
        assert!(err2.contains("A collection used by this action was removed"));
    }

    #[test]
    fn undo_expires_after_5_minutes() {
        let (games, collections, mut prefs) = test_fixture();
        let mut bulk = BulkLibrary::new();

        let (_count, token) = bulk
            .update(
                &json!({"ids": ["game-c"], "action": "hidden", "value": true}),
                &games,
                &collections,
                &mut prefs,
                0.0,
            )
            .unwrap();
        let token = token.unwrap();

        // 300,001 ms later
        let err = bulk
            .restore(&token, &games, &collections, &mut prefs, 300_001.0)
            .unwrap_err();
        assert!(err.contains("Undo expired"));
    }
}
