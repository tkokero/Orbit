use orbit_core::launch::LaunchPlan;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn filename(title: &str) -> String {
    let mut name: String = title
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(100)
        .collect();
    name = name.trim().trim_end_matches(['.', ' ']).to_string();
    if name.is_empty() {
        name = "Game".into();
    }
    let first = name.split('.').next().unwrap().to_ascii_uppercase();
    if [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&first.as_str())
    {
        name.insert_str(0, "Game ");
    }
    name
}
fn quote(argument: &str) -> String {
    let mut output = String::from("\"");
    let mut slashes = 0;
    for ch in argument.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        if ch == '"' {
            output.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
            output.push(ch);
        } else {
            output.extend(std::iter::repeat_n('\\', slashes));
            output.push(ch);
        }
        slashes = 0;
    }
    output.extend(std::iter::repeat_n('\\', slashes * 2));
    output.push('"');
    output
}
pub fn create(
    desktop: &Path,
    title: &str,
    plan: &LaunchPlan,
    smoke: bool,
) -> Result<Value, String> {
    if smoke {
        return Err("Creating desktop shortcuts is disabled in test runs.".into());
    }
    if !desktop.is_absolute() || !desktop.is_dir() {
        return Err("The Windows Desktop folder is unavailable.".into());
    }
    let extension = match plan {
        LaunchPlan::StoreUri { install: false, .. } => "url",
        LaunchPlan::Executable { .. } => "lnk",
        _ => return Err("Install this game before creating its shortcut.".into()),
    };
    let temporary = desktop.join(format!(
        ".orbit-shortcut-{}-{}.{}",
        std::process::id(),
        orbit_core::history::now_millis() as u64,
        extension
    ));
    let mut owned = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|_| "Windows could not stage the shortcut.")?;
    let result = (|| {
        match plan {
            LaunchPlan::StoreUri { uri, .. } => {
                owned
                    .write_all(format!("[InternetShortcut]\r\nURL={uri}\r\n").as_bytes())
                    .and_then(|_| owned.sync_all())
                    .map_err(|_| "Windows could not write the shortcut.")?;
                drop(owned);
            }
            LaunchPlan::Executable { path, args, cwd } => {
                drop(owned);
                link(
                    &temporary,
                    path,
                    &args.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" "),
                    cwd.as_deref().or(path.parent()),
                    title,
                )?;
            }
        }
        let name = filename(title);
        for index in 0..1000 {
            let suffix = if index == 0 {
                String::new()
            } else {
                format!(" (Orbit {index})")
            };
            let target = desktop.join(format!("{name}{suffix}.{extension}"));
            let mut output = match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(output) => output,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Windows could not create the desktop shortcut.".into()),
            };
            let copied = (|| {
                let mut source = fs::File::open(&temporary)?;
                std::io::copy(&mut source, &mut output)?;
                output.sync_all()
            })();
            drop(output);
            if copied.is_err() {
                let _ = fs::remove_file(&target);
                return Err("Windows could not finish the desktop shortcut.".into());
            }
            return Ok(json!({"path":target,"message":"Desktop shortcut created."}));
        }
        Err("Too many desktop shortcuts use this name. Rename one and try again.".into())
    })();
    let _ = fs::remove_file(temporary);
    result
}
fn link(
    destination: &Path,
    target: &Path,
    args: &str,
    cwd: Option<&Path>,
    title: &str,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const SCRIPT: &str = "$ErrorActionPreference='Stop';$d=[Console]::In.ReadToEnd()|ConvertFrom-Json;$w=New-Object -ComObject WScript.Shell;$s=$w.CreateShortcut($d.destination);$s.TargetPath=$d.target;$s.Arguments=$d.arguments;$s.WorkingDirectory=$d.cwd;$s.Description=$d.description;$s.IconLocation=$d.target+',0';$s.Save()";
    let data = json!({"destination":destination,"target":target,"arguments":args,"cwd":cwd,"description":format!("Launch {title}")});
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Windows shortcut support could not start.")?;
    let sent = child
        .stdin
        .take()
        .ok_or("Windows shortcut support is unavailable.")
        .and_then(|mut input| {
            let payload = serde_json::to_vec(&data)
                .map_err(|_| "Windows shortcut data could not be prepared.")?;
            input
                .write_all(&payload)
                .map_err(|_| "Windows shortcut support stopped.")
        });
    if sent.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Windows shortcut support stopped.".into());
    }
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() && destination.metadata().is_ok_and(|m| m.len() > 0) {
                    Ok(())
                } else {
                    Err("Windows could not save the shortcut.".into())
                };
            }
            Err(_) => break,
            _ => {}
        }
        if start.elapsed() > Duration::from_secs(8) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("Windows shortcut creation timed out. Try again.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_arguments_keep_windows_boundaries() {
        assert_eq!(filename("CON"), "Game CON");
        assert_eq!(filename("A:B / C."), "AB  C");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote("C:\\a\\"), "\"C:\\a\\\\\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
    }
    #[test]
    fn creates_real_windows_links_only_in_an_isolated_directory() {
        let root = std::env::temp_dir().join(format!("orbit-shortcut-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let plan = LaunchPlan::Executable {
            path: std::env::current_exe().unwrap(),
            args: vec!["argument with spaces".into()],
            cwd: Some(root.clone()),
        };
        let result = create(&root, "Fixture game", &plan, false).unwrap();
        let bytes = fs::read(result["path"].as_str().unwrap()).unwrap();
        assert!(bytes.len() > 76);
        assert_eq!(&bytes[..4], &[0x4c, 0, 0, 0]);
        let url = create(
            &root,
            "Fixture Steam",
            &LaunchPlan::StoreUri {
                uri: "steam://rungameid/620".into(),
                install: false,
                installed_location: None,
            },
            false,
        )
        .unwrap();
        assert!(
            fs::read_to_string(url["path"].as_str().unwrap())
                .unwrap()
                .contains("URL=steam://rungameid/620")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
