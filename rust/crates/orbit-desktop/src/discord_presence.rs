use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

#[cfg(windows)]
#[path = "discord_presence_pipe.rs"]
mod pipe;

const APPLICATION_ID: &str = "1562367343601123348";

pub fn config(input: &Value) -> Value {
    let ids = |key: &str| {
        let mut seen = HashSet::new();
        input[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|id| !id.is_empty() && id.encode_utf16().count() <= 300 && seen.insert(*id))
            .take(10_000)
            .collect::<Vec<_>>()
    };
    json!({
        "enabled":input["enabled"] == true,
        "clientId":APPLICATION_ID,
        "showNames":input["showNames"] != false,
        "showElapsed":input["showElapsed"] != false,
        "shareIdle":input["shareIdle"] != false,
        "shareBackground":input["shareBackground"] != false,
        "onlySelected":input["onlySelected"] == true,
        "selectedIds":ids("selectedIds"),
        "hiddenIds":ids("hiddenIds"),
    })
}

#[derive(Clone, Default, PartialEq)]
struct Context {
    workspace: String,
    controller: bool,
    guest: bool,
}

pub struct Input {
    pub config: Value,
    pub paused: bool,
    pub visible: bool,
    pub sessions: Vec<Value>,
}

fn foreground(session: &Value) -> bool {
    matches!(
        session["activity"].as_str(),
        Some("foreground" | "fullscreen")
    )
}

#[cfg(windows)]
fn detect_foreground(sessions: &mut [Value]) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    if sessions.is_empty() {
        return;
    }
    let mut pid = 0;
    // The window handle is queried without opening or modifying the game process.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    if pid == 0 {
        return;
    }
    if let Some(session) = sessions
        .iter_mut()
        .find(|session| session["activity"] == "running" && session["pid"] == pid)
    {
        session["activity"] = json!("foreground");
    }
}

fn select<'a>(sessions: &'a [Value], previous: &str) -> Option<&'a Value> {
    let valid = || {
        sessions
            .iter()
            .take(100)
            .filter(|g| g["id"].is_string() && g["title"].is_string())
    };
    valid()
        .find(|g| foreground(g) && g["id"] == previous)
        .or_else(|| valid().find(|g| foreground(g)))
        .or_else(|| valid().find(|g| g["id"] == previous))
        .or_else(|| {
            valid().max_by(|a, b| {
                let since = |g: &Value| g["since"].as_f64().unwrap_or_default();
                since(a).total_cmp(&since(b))
            })
        })
}

fn title(game: &Value) -> String {
    let sanitized: String = game["title"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect();
    let text = sanitized.trim();
    let mut size = 0;
    let short: String = text
        .chars()
        .take_while(|c| {
            size += c.len_utf8();
            size <= 128
        })
        .collect();
    if short.is_empty() {
        "Unknown game".into()
    } else {
        short
    }
}

fn activity(input: &Input, ctx: &Context, game: Option<&Value>, now: f64) -> (Value, bool) {
    let conf = &input.config;
    if ctx.guest || !input.visible && conf["shareBackground"] == false {
        return (Value::Null, true);
    }
    let mut activity = json!({
        "type":0,
        "assets":{"large_image":"orbit_logo","large_text":"Orbit"},
        "buttons":[{"label":"View Orbit on GitHub","url":"https://github.com/tkokero/Orbit"}],
    });
    if let Some(game) = game {
        let includes = |key: &str| {
            conf[key]
                .as_array()
                .is_some_and(|items| items.contains(&game["id"]))
        };
        let hidden = conf["showNames"] == false
            || game["hidden"] == true
            || includes("hiddenIds")
            || conf["onlySelected"] == true && !includes("selectedIds");
        activity["details"] = if hidden {
            json!("Playing a game")
        } else {
            json!(title(game))
        };
        activity["state"] = if foreground(game) {
            json!("Playing")
        } else {
            json!("Running in background")
        };
        if conf["showElapsed"] != false
            && let Some(since) = game["since"].as_f64().filter(|&since| since > 0.0)
        {
            activity["timestamps"] = json!({"start":(since.min(now) / 1000.0).floor()});
        }
        return (activity, hidden);
    }
    if conf["shareIdle"] == false {
        return (Value::Null, true);
    }
    activity["details"] = json!(match ctx.workspace.as_str() {
        "downloads" => "Managing downloads",
        "settings" => "Adjusting settings",
        "friends" => "Viewing friends",
        "store" => "Browsing Radar",
        "tools" => "Browsing tools",
        "shelves" => "Managing shelves",
        "shuffle" => "Choosing a game",
        _ => "Browsing library",
    });
    activity["state"] = json!(if ctx.controller {
        "Controller Mode"
    } else {
        "Desktop Mode"
    });
    (activity, false)
}

#[derive(Default)]
struct State {
    context: Context,
    generation: u64,
    stopped: bool,
    status: Value,
}

#[derive(Default)]
pub struct Presence {
    state: Mutex<State>,
    changed: Condvar,
}

fn status(phase: &str, message: &str) -> Value {
    json!({"phase":phase,"message":message})
}

fn disabled() -> Value {
    status("disabled", "Discord Rich Presence is off.")
}

fn waiting() -> Value {
    status(
        "waiting",
        "Open the Discord desktop app. Orbit will retry automatically.",
    )
}

impl Presence {
    pub fn snapshot(&self, input: &Value) -> Value {
        let conf = config(input);
        let status = if conf["enabled"] != true {
            disabled()
        } else if !cfg!(windows) {
            status(
                "unsupported",
                "Discord Rich Presence is unavailable on this platform.",
            )
        } else {
            self.state
                .lock()
                .ok()
                .map(|s| s.status.clone())
                .filter(|s| !s.is_null() && s["phase"] != "disabled")
                .unwrap_or_else(waiting)
        };
        json!({"config":conf,"status":status})
    }

    pub fn set_context(&self, input: &Value) {
        if let Ok(mut state) = self.state.lock() {
            let workspace = input["workspace"].as_str().unwrap_or("library");
            let next = Context {
                workspace: workspace.chars().take(50).collect(),
                controller: input["controller"] == true,
                guest: input["guest"] == true,
            };
            if state.context != next {
                state.context = next;
                state.generation = state.generation.wrapping_add(1);
                self.changed.notify_one();
            }
        }
    }

    pub fn wake(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_one();
        }
    }

    pub fn stop(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.stopped = true;
            self.changed.notify_one();
        }
    }

    pub fn start(
        self: &Arc<Self>,
        read: impl Fn() -> Option<Input> + Send + 'static,
        notify: impl Fn(Value) + Send + 'static,
    ) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            let service = Arc::clone(self);
            std::thread::Builder::new()
                .name("orbit-discord-presence".into())
                .spawn(move || service.run(read, notify))?;
        }
        #[cfg(not(windows))]
        let _ = (read, notify);
        Ok(())
    }

    #[cfg(windows)]
    fn publish(&self, conf: &Value, next: Value, notify: &impl Fn(Value)) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.status == next {
            return;
        }
        state.status = next.clone();
        drop(state);
        notify(json!({"config":conf,"status":next}));
    }

    #[cfg(windows)]
    fn run(&self, read: impl Fn() -> Option<Input>, notify: impl Fn(Value)) {
        const FAST: Duration = Duration::from_secs(1);
        const IDLE: Duration = Duration::from_secs(60);
        const ACK: Duration = Duration::from_secs(3);
        const CLEAR: Duration = Duration::from_millis(300);
        const BACKOFF: [u64; 5] = [2, 5, 15, 30, 60];
        let mut pipe: Option<pipe::Pipe> = None;
        let mut selected = String::new();
        let mut last = None;
        let mut heartbeat = Instant::now();
        let mut retry_at = Instant::now();
        let mut failures = 0usize;
        let mut previous_config = Value::Null;
        loop {
            let Ok(state) = self.state.lock() else { break };
            if state.stopped {
                break;
            }
            let (generation, context) = (state.generation, state.context.clone());
            drop(state);
            let Some(mut input) = read() else { break };
            input.config = config(&input.config);
            let conf = &input.config;
            let enabled = conf["enabled"] == true;
            if *conf != previous_config {
                previous_config = conf.clone();
                retry_at = Instant::now();
                failures = 0;
            }
            let delay = if !enabled || input.paused {
                if let Some(mut connected) = pipe.take() {
                    let _ = connected.set_activity(&Value::Null, CLEAR);
                }
                last = None;
                failures = 0;
                retry_at = Instant::now();
                let phase = if enabled {
                    status(
                        "paused",
                        "Discord sharing is paused while Orbit is offline.",
                    )
                } else {
                    disabled()
                };
                self.publish(conf, phase, &notify);
                IDLE
            } else if Instant::now() < retry_at {
                FAST.min(retry_at.saturating_duration_since(Instant::now()))
            } else {
                detect_foreground(&mut input.sessions);
                let game = select(&input.sessions, &selected);
                selected = game
                    .and_then(|g| g["id"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                let (activity, hidden) =
                    activity(&input, &context, game, orbit_core::history::now_millis());
                if pipe.is_none() {
                    self.publish(
                        conf,
                        status("connecting", "Connecting to the Discord desktop app…"),
                        &notify,
                    );
                    pipe = pipe::Pipe::connect().ok();
                    last = None;
                    if pipe.is_none() {
                        retry_at = Instant::now() + Duration::from_secs(BACKOFF[failures.min(4)]);
                        failures = failures.saturating_add(1);
                        self.publish(conf, waiting(), &notify);
                    }
                }
                // A context or settings change during the handshake takes priority.
                let superseded = self
                    .state
                    .lock()
                    .map_or(true, |s| s.stopped || s.generation != generation);
                if !superseded
                    && let Some(connected) = &mut pipe
                    && (last.as_ref() != Some(&activity)
                        || heartbeat.elapsed() >= Duration::from_secs(15))
                {
                    match connected.set_activity(&activity, ACK) {
                        Ok(()) => {
                            last = Some(activity.clone());
                            heartbeat = Instant::now();
                            failures = 0;
                            let phase = if activity.is_null() {
                                status("ready", "Discord connected · activity hidden.")
                            } else if game.is_some() && hidden {
                                status("sharing", "Sharing game activity without its name.")
                            } else if game.is_some() {
                                status("sharing", "Sharing current game activity on Discord.")
                            } else {
                                status("ready", "Sharing menu activity on Discord.")
                            };
                            self.publish(conf, phase, &notify);
                        }
                        Err(error) => {
                            pipe = None;
                            last = None;
                            retry_at =
                                Instant::now() + Duration::from_secs(BACKOFF[failures.min(4)]);
                            failures = failures.saturating_add(1);
                            self.publish(conf, status("error", error), &notify);
                        }
                    }
                }
                FAST
            };
            let Ok(state) = self.state.lock() else { break };
            let _wait = self
                .changed
                .wait_timeout_while(state, delay, |s| !s.stopped && s.generation == generation);
        }
        if let Some(mut connected) = pipe {
            let _ = connected.set_activity(&Value::Null, CLEAR);
        }
    }
}
