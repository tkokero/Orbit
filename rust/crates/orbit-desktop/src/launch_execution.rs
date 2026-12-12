//! Execute plans produced by the trusted library resolver on Windows.

#[cfg(not(windows))]
pub(crate) fn execute(
    _: &orbit_core::launch::LaunchPlan,
    _: bool,
) -> Result<Option<std::process::Child>, String> {
    Err("Game launching is available on Windows.".into())
}

#[cfg(not(windows))]
pub(crate) fn execute_with_env(
    _: &orbit_core::launch::LaunchPlan,
    _: bool,
    _: &[(&str, &str)],
) -> Result<Option<std::process::Child>, String> {
    Err("Game launching is available on Windows.".into())
}

#[cfg(windows)]
pub(crate) use windows::{execute, execute_with_env};

#[cfg(windows)]
mod windows {
    use orbit_core::launch::LaunchPlan;
    use std::{
        ffi::c_void,
        fs, io,
        mem::size_of,
        os::windows::process::CommandExt,
        path::{Component, Path, Prefix},
        process::{Child, Command, Stdio},
        ptr::{null, null_mut},
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Store {
        Steam,
        Epic,
        Ubisoft,
        Ea,
        BattleNet,
        Gog,
        Roblox,
        Xbox,
    }

    impl Store {
        fn name(self) -> &'static str {
            match self {
                Self::Steam => "Steam",
                Self::Epic => "Epic Games Launcher",
                Self::Ubisoft => "Ubisoft Connect",
                Self::Ea => "EA app",
                Self::BattleNet => "Battle.net",
                Self::Gog => "GOG Galaxy",
                Self::Roblox => "Roblox",
                Self::Xbox => "Xbox",
            }
        }
    }

    fn allowed_store(uri: &str, install: bool) -> Result<Store, String> {
        let steam = if install {
            "steam://install/"
        } else {
            "steam://rungameid/"
        };
        if let Some(rest) = uri.strip_prefix(steam) {
            if rest
                .parse::<u32>()
                .is_ok_and(|number| number > 0 && number.to_string() == rest)
            {
                return Ok(Store::Steam);
            }
            if !install && let Some((id, args_part)) = rest.split_once("//") {
                let valid_id = id
                    .parse::<u32>()
                    .is_ok_and(|number| number > 0 && number.to_string() == id);
                let args = args_part.strip_suffix('/').unwrap_or(args_part);
                let valid_args = !args.is_empty()
                    && args.len() <= 2048
                    && !args.contains('/')
                    && !args.contains('?')
                    && !args.contains('#')
                    && !args.chars().any(char::is_control);
                if valid_id && valid_args {
                    return Ok(Store::Steam);
                }
            }
        }
        let epic = if install {
            matches!(
                uri,
                "com.epicgames.launcher://library" | "com.epicgames.launcher://store/library"
            )
        } else {
            uri.strip_prefix("com.epicgames.launcher://apps/")
                .and_then(|value| value.strip_suffix("?action=launch&silent=true"))
                .is_some_and(|value| {
                    let ids = value.split("%3A");
                    value.len() <= 610
                        && ids.clone().count() <= 3
                        && ids.into_iter().all(|id| {
                            if id.is_empty()
                                || id.len() > 200
                                || !id.as_bytes()[0].is_ascii_alphanumeric()
                            {
                                return false;
                            }
                            let bytes = id.as_bytes();
                            let mut i = 0;
                            while i < bytes.len() {
                                let b = bytes[i];
                                if b.is_ascii_alphanumeric() || b"_-.".contains(&b) {
                                    i += 1;
                                } else if b == b'%' && i + 2 < bytes.len() {
                                    let (h1, h2) = (bytes[i + 1], bytes[i + 2]);
                                    if !h1.is_ascii_hexdigit() || !h2.is_ascii_hexdigit() {
                                        return false;
                                    }
                                    let pair = [h1.to_ascii_uppercase(), h2.to_ascii_uppercase()];
                                    if matches!(&pair, b"25" | b"2F" | b"5C" | b"00") {
                                        return false;
                                    }
                                    i += 3;
                                } else {
                                    return false;
                                }
                            }
                            true
                        })
                })
        };
        if epic {
            return Ok(Store::Epic);
        }
        let clean = uri.len() <= 1024
            && !uri
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "\"<>".contains(c));
        if clean {
            if uri.starts_with("uplay://launch/") || uri.starts_with("uplay://open/") {
                return Ok(Store::Ubisoft);
            }
            if uri.starts_with("origin2://") || uri.starts_with("ea://") {
                return Ok(Store::Ea);
            }
            if uri.starts_with("battlenet://") {
                return Ok(Store::BattleNet);
            }
            if uri.starts_with("goggalaxy://") {
                return Ok(Store::Gog);
            }
            if uri.starts_with("roblox://") || uri.starts_with("https://www.roblox.com/") {
                return Ok(Store::Roblox);
            }
            if uri.starts_with("shell:AppsFolder\\") {
                return Ok(Store::Xbox);
            }
        }
        Err("The selected game has an invalid launcher link. Refresh your library.".into())
    }

    fn local_path(path: &Path) -> bool {
        if !path.is_absolute()
            || !matches!(
                path.components().next(),
                Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
            )
        {
            return false;
        }
        path.to_str().is_some_and(|value| {
            let relative = value[3..].trim_end_matches(['/', '\\']);
            value.encode_utf16().count() <= 4096
                && (relative.is_empty()
                    || relative.split(['/', '\\']).all(|part| {
                        !part.is_empty()
                            && !part.ends_with(['.', ' '])
                            && !part
                                .chars()
                                .any(|c| c.is_control() || "<>:\"|?*".contains(c))
                    }))
        })
    }

    fn check_folder(path: &Path, purpose: &str) -> Result<(), String> {
        if !local_path(path) {
            return Err(format!("Choose an absolute local {purpose}."));
        }
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => Ok(()),
            Ok(_) => Err(format!("The {purpose} is not a folder.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(format!(
                "The {purpose} is unavailable. Reconnect its drive or choose it again."
            )),
            Err(error) => Err(format!("Windows could not access the {purpose}. {error}")),
        }
    }

    fn check_executable(path: &Path) -> Result<(), String> {
        if !local_path(path)
            || path
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
        {
            return Err("Choose an absolute local .exe path.".into());
        }
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => Ok(()),
            Ok(_) => Err("The selected executable is not a file.".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(
                "The game executable is unavailable. Reconnect its drive or choose it again."
                    .into(),
            ),
            Err(error) => Err(format!(
                "Windows could not access the game executable. {error}"
            )),
        }
    }

    enum Prepared<'a> {
        Store {
            uri: &'a str,
            store: Store,
        },
        Executable {
            path: &'a Path,
            args: &'a [String],
            cwd: &'a Path,
        },
    }

    fn prepare(plan: &LaunchPlan) -> Result<Prepared<'_>, String> {
        match plan {
            LaunchPlan::StoreUri {
                uri,
                install,
                installed_location,
            } => {
                let store = allowed_store(uri, *install)?;
                if let Some(path) = installed_location {
                    check_folder(path, "installation folder")?;
                }
                Ok(Prepared::Store { uri, store })
            }
            LaunchPlan::Executable { path, args, cwd } => {
                check_executable(path)?;
                if args.len() > 64
                    || args
                        .iter()
                        .any(|arg| arg.contains('\0') || arg.encode_utf16().count() > 2048)
                {
                    return Err("Choose up to 64 valid game arguments.".into());
                }
                let cwd = cwd
                    .as_deref()
                    .or_else(|| path.parent())
                    .ok_or("Choose a starting folder for this game.")?;
                check_folder(cwd, "starting folder")?;
                Ok(Prepared::Executable { path, args, cwd })
            }
        }
    }

    const SEE_MASK_FLAG_NO_UI: u32 = 0x00000400;
    const SW_SHOWNORMAL: i32 = 1;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const DETACHED_PROCESS: u32 = 0x00000008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;

    #[repr(C)]
    struct ShellExecuteInfoW {
        size: u32,
        mask: u32,
        window: *mut c_void,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
        result: *mut c_void,
        id_list: *mut c_void,
        class: *const u16,
        class_key: *mut c_void,
        hotkey: u32,
        icon_or_monitor: *mut c_void,
        process: *mut c_void,
    }

    #[link(name = "Shell32")]
    unsafe extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }

    #[link(name = "Ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }

    // Local to the calling thread. Successful initializations must be balanced.
    struct Apartment;

    impl Apartment {
        fn initialize() -> Result<Self, String> {
            // SAFETY: The reserved pointer must be null. These flags request an STA.
            let result = unsafe {
                CoInitializeEx(
                    null_mut(),
                    COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                )
            };
            if result < 0 {
                return Err(format!(
                    "Windows could not prepare the store launcher (0x{:08X}).",
                    result as u32
                ));
            }
            Ok(Self)
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: This balances a successful initialization on this thread.
            unsafe { CoUninitialize() };
        }
    }

    fn store_error(store: Store, error: io::Error, legacy_result: usize) -> String {
        let name = store.name();
        match (error.raw_os_error(), legacy_result) {
            (Some(1155), _) | (_, 27 | 31) => {
                format!(
                    "Windows has no app registered for {name} links. Install or repair {name} and try again."
                )
            }
            (Some(2 | 3), _) | (_, 2 | 3) => {
                format!("Windows could not find {name}. Install or repair it and try again.")
            }
            (Some(5), _) => {
                format!("Windows denied access to {name}. Open it directly and try again.")
            }
            (Some(1223), _) => format!("Opening {name} was canceled."),
            (None | Some(0), _) => {
                format!("Windows could not open {name}. Open it directly and try again.")
            }
            _ => format!("Windows could not open {name}. {error}"),
        }
    }

    fn open_store(uri: &str, store: Store) -> Result<(), String> {
        let _apartment = Apartment::initialize()?;
        let verb = ['o' as u16, 'p' as u16, 'e' as u16, 'n' as u16, 0];
        let target: Vec<u16> = uri.encode_utf16().chain([0]).collect();
        let mut info = ShellExecuteInfoW {
            size: size_of::<ShellExecuteInfoW>() as u32,
            mask: SEE_MASK_FLAG_NO_UI,
            window: null_mut(),
            verb: verb.as_ptr(),
            file: target.as_ptr(),
            parameters: null(),
            directory: null(),
            show: SW_SHOWNORMAL,
            result: null_mut(),
            id_list: null_mut(),
            class: null(),
            class_key: null_mut(),
            hotkey: 0,
            icon_or_monitor: null_mut(),
            process: null_mut(),
        };
        // SAFETY: The struct matches SHELLEXECUTEINFOW and the UTF-16 strings
        // are NUL-terminated, valid for the call, and contain allowlisted data.
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            let error = io::Error::last_os_error();
            return Err(store_error(store, error, info.result as usize));
        }
        Ok(())
    }

    fn spawn_executable(
        path: &Path,
        args: &[String],
        cwd: &Path,
        extra_env: &[(&str, &str)],
    ) -> Result<Child, String> {
        let mut cmd = Command::new(path);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.spawn().map_err(|error| match error.raw_os_error() {
            Some(2 | 3) => "The game executable or its starting folder disappeared. Refresh your library.".into(),
            Some(740) => "This executable requires administrator permissions. Use its launcher or open it directly in Windows.".into(),
            Some(193) => "Windows could not run the selected file as a game executable.".into(),
            _ => format!("Windows could not start the game. {error}"),
        })
    }

    /// A dry run performs all path and route checks without contacting a launcher or spawning.
    pub(crate) fn execute(plan: &LaunchPlan, dry_run: bool) -> Result<Option<Child>, String> {
        execute_with_env(plan, dry_run, &[])
    }

    pub(crate) fn execute_with_env(
        plan: &LaunchPlan,
        dry_run: bool,
        extra_env: &[(&str, &str)],
    ) -> Result<Option<Child>, String> {
        let target = prepare(plan)?;
        if dry_run {
            return Ok(None);
        }
        match target {
            Prepared::Store { uri, store } => open_store(uri, store).map(|()| None),
            Prepared::Executable { path, args, cwd } => {
                spawn_executable(path, args, cwd, extra_env).map(Some)
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::path::PathBuf;

        #[test]
        fn dry_run_accepts_only_the_intended_native_store_routes() {
            for (uri, install) in [
                ("steam://rungameid/379720", false),
                ("steam://rungameid/438100//--no-vr/", false),
                ("steam://install/379720", true),
                (
                    "com.epicgames.launcher://apps/ns%3Aitem%3AGame?action=launch&silent=true",
                    false,
                ),
                ("com.epicgames.launcher://library", true),
                ("com.epicgames.launcher://store/library", true),
            ] {
                assert!(
                    execute(
                        &LaunchPlan::StoreUri {
                            uri: uri.into(),
                            install,
                            installed_location: None,
                        },
                        true
                    )
                    .is_ok()
                );
            }
            for (uri, install) in [
                ("steam://rungameid/01", false),
                ("steam://rungameid/12", true),
                ("steam://uninstall/12", true),
                ("steam://rungameid/12?x=1", false),
                ("https://example.invalid/steam", false),
                (
                    "com.epicgames.launcher://apps/%2e%2e?action=launch&silent=true",
                    false,
                ),
                (
                    "com.epicgames.launcher://apps/ns%3A%3AGame?action=launch&silent=true",
                    false,
                ),
                (
                    "com.epicgames.launcher://apps/Game?action=uninstall&silent=true",
                    false,
                ),
                ("com.epicgames.launcher://library", false),
            ] {
                assert!(
                    execute(
                        &LaunchPlan::StoreUri {
                            uri: uri.into(),
                            install,
                            installed_location: None,
                        },
                        true
                    )
                    .is_err(),
                    "{uri}"
                );
            }
        }

        #[test]
        fn dry_run_checks_existing_files_and_working_directories_without_spawning() {
            let root =
                std::env::temp_dir().join(format!("orbit-launch-fixture-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            let executable = root.join("Fixture Game.exe");
            let exe_directory = root.join("Directory.exe");
            fs::write(&executable, b"This test fixture is not executable code.").unwrap();
            fs::create_dir(&exe_directory).unwrap();

            let args = vec!["--mode".into(), "value with spaces".into(), "x&y".into()];
            let game = LaunchPlan::Executable {
                path: executable.clone(),
                args: args.clone(),
                cwd: None,
            };
            let Ok(Prepared::Executable {
                path,
                args: actual_args,
                cwd,
            }) = prepare(&game)
            else {
                panic!("The inert fixture should pass filesystem checks.");
            };
            assert_eq!(path, executable);
            assert_eq!(actual_args, args);
            assert_eq!(cwd, root);
            assert!(execute(&game, true).unwrap().is_none());
            for path in [
                root.join("Missing.exe"),
                exe_directory.clone(),
                PathBuf::from(r"relative.exe"),
                PathBuf::from(r"C:\Games\..\Game.exe"),
                PathBuf::from(r"\\?\C:\Games\Game.exe"),
                PathBuf::from(r"\\server\Games\Game.exe"),
            ] {
                assert!(
                    execute(
                        &LaunchPlan::Executable {
                            path,
                            args: vec![],
                            cwd: None,
                        },
                        true
                    )
                    .is_err()
                );
            }
            assert!(
                execute(
                    &LaunchPlan::Executable {
                        path: executable.clone(),
                        args: vec!["bad\0arg".into()],
                        cwd: None,
                    },
                    true
                )
                .is_err()
            );
            assert!(
                execute(
                    &LaunchPlan::Executable {
                        path: executable.clone(),
                        args: vec![],
                        cwd: Some(executable.clone()),
                    },
                    true
                )
                .is_err()
            );
            assert!(
                execute(
                    &LaunchPlan::StoreUri {
                        uri: "steam://rungameid/12".into(),
                        install: false,
                        installed_location: Some(root.join("Unavailable")),
                    },
                    true
                )
                .is_err()
            );

            fs::remove_file(executable).unwrap();
            fs::remove_dir(exe_directory).unwrap();
            fs::remove_dir(root).unwrap();
        }

        #[test]
        fn missing_or_broken_handlers_offer_specific_recovery() {
            let error = |code| io::Error::from_raw_os_error(code);
            assert!(store_error(Store::Steam, error(1155), 0).contains("registered for Steam"));
            assert!(
                store_error(Store::Epic, error(0), 31)
                    .contains("registered for Epic Games Launcher")
            );
            assert!(
                store_error(Store::Epic, error(2), 0)
                    .contains("could not find Epic Games Launcher")
            );
            assert!(store_error(Store::Steam, error(1223), 0).contains("was canceled"));
        }

        #[test]
        fn native_dispatch_info_matches_the_windows_abi() {
            let expected = if size_of::<usize>() == 8 { 112 } else { 60 };
            assert_eq!(size_of::<ShellExecuteInfoW>(), expected);
        }
    }
}
