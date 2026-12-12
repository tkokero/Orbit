use serde_json::Value;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{Manager, WebviewWindow, window::Color};

pub(crate) struct StartupPresentation {
    smoke: bool,
    minimize_on_login: bool,
    start_hidden_background: bool,
    released: AtomicBool,
    reopened: AtomicBool,
    open_requested: AtomicBool,
    pending_command: Mutex<Option<Value>>,
}

impl StartupPresentation {
    pub(crate) fn new(smoke: bool, minimize_on_login: bool, start_hidden_background: bool) -> Self {
        Self {
            smoke,
            minimize_on_login,
            start_hidden_background,
            released: AtomicBool::new(false),
            reopened: AtomicBool::new(false),
            open_requested: AtomicBool::new(false),
            pending_command: Mutex::new(None),
        }
    }

    pub(crate) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    pub(crate) fn is_reopened(&self) -> bool {
        self.reopened.load(Ordering::Acquire)
    }

    pub(crate) fn prepare_reopen(&self, command: Option<Value>) -> bool {
        self.released.store(false, Ordering::Release);
        self.reopened.store(true, Ordering::Release);
        self.open_requested.store(true, Ordering::Release);
        if let Ok(mut guard) = self.pending_command.lock() {
            *guard = command;
        }
        true
    }
}

pub(crate) fn open(window: &WebviewWindow) {
    let presentation = window.state::<StartupPresentation>();
    if presentation.smoke {
        return;
    }
    if !presentation.released.load(Ordering::Relaxed) {
        presentation.open_requested.store(true, Ordering::Relaxed);
        return;
    }
    show_and_focus(window);
}

fn show_and_focus(window: &WebviewWindow) {
    let _ = window.show();
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    let _ = window.set_focus();
}

// Tray callbacks and both release routes run on the GUI thread.
fn release(window: &WebviewWindow, background: Option<[u8; 3]>, watchdog: bool) {
    let presentation = window.state::<StartupPresentation>();
    if presentation.smoke || presentation.released.swap(true, Ordering::Relaxed) {
        return;
    }
    if watchdog {
        crate::crash_diag::record(
            "Orbit startup did not signal readiness before the window deadline.",
        );
    }
    if let Some([red, green, blue]) = background {
        let _ = window.set_background_color(Some(Color(red, green, blue, 255)));
    }
    if presentation.open_requested.load(Ordering::Relaxed) {
        show_and_focus(window);
    } else if presentation.start_hidden_background {
        // Automatic background update while playing: keep Orbit unloaded/hidden until the user opens it.
        let _ = window.hide();
    } else {
        if presentation.minimize_on_login {
            let _ = window.minimize();
        }
        if let Err(error) = window.show() {
            crate::crash_diag::record(&format!("Orbit could not show its window: {error}"));
        }
    }
    if let Ok(mut pending) = presentation.pending_command.lock()
        && let Some(cmd) = pending.take()
    {
        let script = format!("window.orbitTrayActions?.run({cmd}).catch(()=>{{}});");
        let _ = window.eval(&script);
    }
}

#[tauri::command]
pub(crate) fn orbit_startup_ready(
    window: WebviewWindow,
    background: Option<[u8; 3]>,
) -> Result<(), String> {
    super::trusted(&window)?;
    let view = window.clone();
    window
        .run_on_main_thread(move || release(&view, background, false))
        .map_err(|error| error.to_string())
}

pub(crate) fn start_watchdog(window: WebviewWindow) {
    if let Err(error) = std::thread::Builder::new()
        .name("orbit-startup-watchdog".into())
        .spawn({
            let window = window.clone();
            move || {
                std::thread::sleep(Duration::from_secs(12));
                let view = window.clone();
                let _ = window.run_on_main_thread(move || release(&view, None, true));
            }
        })
    {
        crate::crash_diag::record(&format!(
            "Orbit could not start its startup watchdog: {error}"
        ));
        release(&window, None, true);
    }
}
