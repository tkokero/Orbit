use orbit_core::history::now_millis;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    process::Child,
    sync::{Arc, Mutex},
};
use tauri::{Emitter, Manager};

struct Session {
    pid: u32,
    title: String,
    since: f64,
    requires_game_window: bool,
}

#[derive(Default)]
pub struct Sessions(Mutex<BTreeMap<String, Session>>);

fn rows(
    sessions: &BTreeMap<String, Session>,
    window_activity: impl Fn(u32) -> &'static str,
) -> Vec<Value> {
    let now = now_millis();
    sessions
        .iter()
        .filter_map(|(id, session)| {
            let activity = if session.requires_game_window {
                let activity = window_activity(session.pid);
                if activity == "no-window" {
                    return None;
                }
                activity
            } else {
                "running"
            };
            Some(json!({
                "id":id,"pid":session.pid,"title":session.title,"since":session.since,
                "activity":activity,"seconds":((now-session.since)/1000.0).max(0.0)
            }))
        })
        .collect()
}

impl Sessions {
    pub fn snapshot(&self) -> Vec<Value> {
        self.0
            .lock()
            .map(|sessions| rows(&sessions, crate::game_tracking::window_activity))
            .unwrap_or_default()
    }

    pub fn track(
        self: &Arc<Self>,
        window: tauri::WebviewWindow,
        id: String,
        title: String,
        mut child: Child,
        requires_game_window: bool,
    ) {
        let since = now_millis();
        let pid = child.id();
        {
            let Ok(mut sessions) = self.0.lock() else {
                return;
            };
            if sessions.len() >= 64 || sessions.contains_key(&id) {
                return;
            }
            sessions.insert(
                id.clone(),
                Session {
                    pid,
                    title: title.clone(),
                    since,
                    requires_game_window,
                },
            );
        }
        self.notify(&window);
        let state = Arc::clone(self);
        let (finish_id, finish_window) = (id.clone(), window.clone());
        if std::thread::Builder::new()
            .name("orbit-game-session".into())
            .spawn(move || {
                if let Err(error) = child.wait() {
                    eprintln!("Could not observe game process exit: {error}");
                }
                state.finish(&window, &id);
            })
            .is_err()
        {
            self.finish(&finish_window, &finish_id);
        }
    }

    fn finish(&self, window: &tauri::WebviewWindow, id: &str) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(id);
        }
        self.notify(window);
    }
    fn notify(&self, window: &tauri::WebviewWindow) {
        let backend = window.state::<Arc<crate::Backend>>();
        let _ = window.emit_to(
            "main",
            "orbit-sessions-update",
            crate::current_sessions(&backend),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resident_roblox_player_cannot_reintroduce_a_closed_session() {
        let sessions = BTreeMap::from([
            ("roblox".into(), Session {
                pid: 7, title: "Roblox".into(), since: now_millis(), requires_game_window: true,
            }),
            ("other".into(), Session {
                pid: 8, title: "Other".into(), since: now_millis(), requires_game_window: false,
            }),
        ]);
        for activity in ["foreground", "background", "minimized"] {
            let visible = rows(&sessions, |_| activity);
            assert_eq!(visible.len(), 2);
            assert_eq!(visible.iter().find(|row| row["id"] == "roblox").unwrap()["activity"], activity);
        }
        let closed = rows(&sessions, |_| "no-window");
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0]["id"], "other");
        assert_eq!(closed[0]["activity"], "running");
    }
}
