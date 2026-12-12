use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Save,
    Stop,
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Save => "Save",
            Self::Stop => "Stop",
        })
    }
}

const MODIFIER_NAMES: [&str; 4] = ["Control", "Alt", "Shift", "Super"];
const INVALID: &str = "Use a function key, or Ctrl, Alt, Shift or Super with a letter or number.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Function(u8),
    Alphanumeric(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shortcut {
    modifiers: [bool; 4],
    key: Key,
}

impl Shortcut {
    fn parse(input: &str) -> Result<Self, String> {
        if input.encode_utf16().count() > 70 || input.chars().any(char::is_control) {
            return Err(INVALID.into());
        }
        let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
        let compact = compact.to_ascii_uppercase();
        let mut parts = compact.rsplit('+');
        let key_name = parts.next().ok_or(INVALID)?;
        let mut modifiers = [false; 4];
        for part in parts {
            let index = match part {
                "CONTROL" | "CTRL" => 0,
                "ALT" => 1,
                "SHIFT" => 2,
                "SUPER" | "META" => 3,
                _ => return Err(INVALID.into()),
            };
            if std::mem::replace(&mut modifiers[index], true) {
                return Err(INVALID.into());
            }
        }
        let key = match key_name.as_bytes() {
            &[byte] if byte.is_ascii_alphanumeric() && modifiers.contains(&true) => {
                Key::Alphanumeric(byte)
            }
            _ => key_name
                .strip_prefix('F')
                .and_then(|number| number.parse::<u8>().ok())
                .filter(|number| (1..=24).contains(number) && key_name == format!("F{number}"))
                .map(Key::Function)
                .ok_or(INVALID)?,
        };
        Ok(Self { modifiers, key })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (selected, name) in self.modifiers.into_iter().zip(MODIFIER_NAMES) {
            if selected {
                write!(formatter, "{name}+")?;
            }
        }
        match self.key {
            Key::Function(number) => write!(formatter, "F{number}"),
            Key::Alphanumeric(byte) => write!(formatter, "{}", char::from(byte)),
        }
    }
}

pub(crate) fn normalize(input: &str) -> Result<String, String> {
    Shortcut::parse(input).map(|shortcut| shortcut.to_string())
}

#[cfg(windows)]
pub(crate) use native::Hotkeys;

#[cfg(not(windows))]
pub(crate) struct Hotkeys;

#[cfg(not(windows))]
impl Hotkeys {
    pub(crate) fn register(
        _save: &str,
        _stop: &str,
        _callback: impl Fn(Action) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Err("Global capture shortcuts are only available on Windows.".into())
    }
}

#[cfg(windows)]
mod native {
    use super::{Action, Key, Shortcut};
    use std::{
        io,
        ptr::null_mut,
        sync::mpsc::{self, Receiver, Sender, TryRecvError},
        thread::{self, JoinHandle},
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::ERROR_HOTKEY_ALREADY_REGISTERED,
        UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
                UnregisterHotKey, VK_F1,
            },
            WindowsAndMessaging::{MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, WM_HOTKEY},
        },
    };

    const SAVE_ID: i32 = 1;
    const STOP_ID: i32 = 2;
    const POLL: Duration = Duration::from_millis(20);
    const SHUTDOWN_WAIT: Duration = Duration::from_millis(250);

    pub(crate) struct Hotkeys {
        stop: Sender<()>,
        finished: Receiver<()>,
        worker: Option<JoinHandle<()>>,
    }

    struct Registration(i32);

    impl Registration {
        fn new(id: i32, action: Action, shortcut: Shortcut) -> Result<Self, String> {
            let modifiers = shortcut
                .modifiers
                .into_iter()
                .zip([MOD_CONTROL, MOD_ALT, MOD_SHIFT, MOD_WIN])
                .filter_map(|(selected, flag)| selected.then_some(flag))
                .fold(MOD_NOREPEAT, |mask, flag| mask | flag);
            let key = match shortcut.key {
                Key::Function(number) => u32::from(VK_F1) + u32::from(number) - 1,
                Key::Alphanumeric(byte) => u32::from(byte),
            };
            // A null HWND binds each shortcut to the worker's own message queue.
            if unsafe { RegisterHotKey(null_mut(), id, modifiers, key) } == 0 {
                let error = io::Error::last_os_error();
                return Err(
                    if error.raw_os_error() == Some(ERROR_HOTKEY_ALREADY_REGISTERED as i32) {
                        format!(
                            "The {action} shortcut {shortcut} is already registered. Choose a different shortcut."
                        )
                    } else {
                        format!(
                            "Windows could not register the {action} shortcut {shortcut} ({error}). Choose a different shortcut."
                        )
                    },
                );
            }
            Ok(Self(id))
        }
    }

    impl Drop for Registration {
        fn drop(&mut self) {
            unsafe { UnregisterHotKey(null_mut(), self.0) };
        }
    }

    impl Hotkeys {
        /// The callback runs on the registration thread. It should dispatch work and return promptly.
        pub(crate) fn register(
            save: &str,
            stop: &str,
            callback: impl Fn(Action) + Send + Sync + 'static,
        ) -> Result<Self, String> {
            let save = Shortcut::parse(save).map_err(|error| format!("Save shortcut: {error}"))?;
            let stop = Shortcut::parse(stop).map_err(|error| format!("Stop shortcut: {error}"))?;
            if save == stop {
                return Err("Save and Stop need different shortcuts.".into());
            }
            let (stop_tx, stop_rx) = mpsc::channel();
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            let (finished_tx, finished_rx) = mpsc::channel();
            let worker = thread::Builder::new()
                .name("orbit-capture-hotkeys".into())
                .spawn(move || {
                    let mut message = MSG::default();
                    unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
                    let registrations =
                        Registration::new(SAVE_ID, Action::Save, save).and_then(|save| {
                            Registration::new(STOP_ID, Action::Stop, stop).map(|stop| (save, stop))
                        });
                    match registrations {
                        Ok(_registrations) => {
                            if ready_tx.send(Ok(())).is_ok() {
                                poll(&stop_rx, callback);
                            }
                        }
                        Err(error) => {
                            let _ = ready_tx.send(Err(error));
                        }
                    }
                    let _ = finished_tx.send(());
                })
                .map_err(|error| {
                    format!("Could not start the capture shortcut worker ({error}).")
                })?;
            let registration = Self {
                stop: stop_tx,
                finished: finished_rx,
                worker: Some(worker),
            };
            ready_rx
                .recv_timeout(Duration::from_secs(2))
                .map_err(|_| {
                    "Windows did not confirm capture shortcut registration.".to_string()
                })??;
            Ok(registration)
        }
    }

    impl Drop for Hotkeys {
        fn drop(&mut self) {
            let _ = self.stop.send(());
            if let Some(worker) = self.worker.take()
                && worker.thread().id() != thread::current().id()
            {
                let _ = self.finished.recv_timeout(SHUTDOWN_WAIT);
                if worker.is_finished() {
                    let _ = worker.join();
                }
            }
        }
    }

    fn poll(stop: &Receiver<()>, callback: impl Fn(Action)) {
        let mut message = MSG::default();
        while matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
            if unsafe { PeekMessageW(&mut message, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }
                == 0
            {
                if !matches!(
                    stop.recv_timeout(POLL),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
                continue;
            }
            match message.wParam as i32 {
                SAVE_ID => callback(Action::Save),
                STOP_ID => callback(Action::Stop),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normalized_capture_defaults_and_function_key_bounds() {
        assert_eq!(normalize("F8").unwrap(), "F8");
        assert_eq!(normalize("Control+Alt+F9").unwrap(), "Control+Alt+F9");
        assert_eq!(normalize("F1").unwrap(), "F1");
        assert_eq!(normalize("f24").unwrap(), "F24");
    }

    #[test]
    fn normalizes_modifier_aliases_and_order() {
        assert_eq!(normalize("shift + ctrl + a").unwrap(), "Control+Shift+A");
        assert_eq!(normalize("meta+alt+9").unwrap(), "Alt+Super+9");
        assert_eq!(
            Shortcut::parse("Super+Shift+Control+Alt+A"),
            Shortcut::parse("alt+CTRL+shift+meta+a")
        );
    }

    #[test]
    fn rejects_ambiguous_or_unsupported_shortcuts() {
        for input in [
            "",
            "A",
            "9",
            "F0",
            "F01",
            "F25",
            "F+1",
            "Ctrl+Ctrl+X",
            "Alt+Control+Ctrl+9",
            "Ctrl++A",
            "Ctrl+F1+",
            "Ctrl+Enter",
            "Ctrl+é",
            "Ctrl+\tA",
        ] {
            assert!(normalize(input).is_err(), "{input} was accepted");
        }
    }
}
