use serde_json::{Value, json};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::Win32::Networking::WinHttp::*;
struct Handle(*mut c_void);
impl Handle {
    fn new(value: *mut c_void) -> Result<Self, String> {
        if value.is_null() {
            Err(network_error())
        } else {
            Ok(Self(value))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Each handle is owned by this request and closed before its parent.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn network_error() -> String {
    "Could not reach Steam. Check your connection and try again.".into()
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn request(hostname: &str, path: &str) -> Result<Value, String> {
    let bytes = request_bytes(hostname, path, 2 * 1024 * 1024)?;
    serde_json::from_slice(&bytes).map_err(|_| "The service returned an invalid response.".into())
}

pub fn request_with_cookie(
    hostname: &str,
    path: &str,
    cookie_header: &str,
    limit: usize,
) -> Result<Value, String> {
    if hostname != "store.steampowered.com" {
        return Err("Unsupported authenticated service.".into());
    }
    let started = std::time::Instant::now();
    let agent = wide("Orbit");
    let host = wide(hostname);
    let method = wide("GET");
    let path_w = wide(path);
    let headers_w = wide(&format!("Cookie: {cookie_header}\r\n"));
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 5000, 5000, 12000, 12000) == 0 {
            return Err(network_error());
        }
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const disabled).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(
                request.0,
                headers_w.as_ptr(),
                (headers_w.len() - 1) as u32,
                null(),
                0,
                0,
                0,
            ) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(network_error());
        }
        let mut status = 0u32;
        let mut size = 4u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
            || status != 200
        {
            return Err(format!("Steam returned status {status}."));
        }
        let mut body = Vec::new();
        let mut buffer = [0u8; 16_384];
        loop {
            if started.elapsed().as_secs() >= 15 {
                return Err(network_error());
            }
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(network_error());
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > limit {
                return Err("The service returned too much data.".into());
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }
        serde_json::from_slice(&body)
            .map_err(|_| "The service returned an invalid response.".into())
    }
}

pub fn request_bytes(hostname: &str, path: &str, limit: usize) -> Result<Vec<u8>, String> {
    if ![
        "api.steampowered.com",
        "store.steampowered.com",
        "api.github.com",
        "www.gamesradar.com",
    ]
    .contains(&hostname)
    {
        return Err("Unsupported service.".into());
    }
    request_host_bytes(hostname, path, limit, false)
}

pub fn request_url_bytes(url_str: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut current = tauri::Url::parse(url_str).map_err(|_| "Unsupported image URL.".to_string())?;
    for _ in 0..=4 {
        if current.scheme() != "https"
            || !current.username().is_empty()
            || current.password().is_some()
            || current.port().is_some()
        {
            return Err("Only public HTTPS resources can be loaded.".into());
        }
        let host = current.host_str().ok_or("Invalid URL host.")?.to_owned();
        let low = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
        if !low.contains('.')
            || low.parse::<std::net::IpAddr>().is_ok()
            || ["localhost", "local", "internal", "test", "invalid"]
                .iter()
                .any(|tld| low == *tld || low.ends_with(&format!(".{tld}")))
        {
            return Err("Only public HTTPS resources can be loaded.".into());
        }
        let path_q = match current.query() {
            Some(q) => format!("{}?{}", current.path(), q),
            None => current.path().to_owned(),
        };
        match request_host_bytes_or_redirect(&host, &path_q, limit)? {
            Ok(bytes) => return Ok(bytes),
            Err(location) => {
                current = current
                    .join(&location)
                    .map_err(|_| "Unsupported redirect URL.".to_string())?;
            }
        }
    }
    Err("Too many redirects.".into())
}

fn request_host_bytes(
    hostname: &str,
    path: &str,
    limit: usize,
    follow_redirects: bool,
) -> Result<Vec<u8>, String> {
    match request_host_bytes_inner(hostname, path, limit, follow_redirects)? {
        Ok(bytes) => Ok(bytes),
        Err(_) => Err("Unexpected redirect.".into()),
    }
}

fn request_host_bytes_or_redirect(
    hostname: &str,
    path: &str,
    limit: usize,
) -> Result<Result<Vec<u8>, String>, String> {
    request_host_bytes_inner(hostname, path, limit, true)
}

fn trusted_download_host(host: &str) -> bool {
    let low = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    matches!(
        low.as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
    )
}

pub fn download_github_file(
    url_str: &str,
    part_path: &std::path::Path,
    limit: u64,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    use std::{fs::OpenOptions, io::Write};
    let mut current = tauri::Url::parse(url_str).map_err(|_| "Unsupported update URL.".to_string())?;
    for _ in 0..=6 {
        if current.scheme() != "https"
            || !current.username().is_empty()
            || current.password().is_some()
            || current.port().is_some()
        {
            return Err("Only HTTPS GitHub release URLs are allowed.".into());
        }
        let host = current.host_str().ok_or("Invalid update host.")?.to_owned();
        if !trusted_download_host(&host) {
            return Err("Untrusted update host.".into());
        }
        let path_q = match current.query() {
            Some(q) => format!("{}?{}", current.path(), q),
            None => current.path().to_owned(),
        };
        let mut total_expected: Option<u64> = None;
        let mut downloaded: u64 = 0;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(part_path)
            .map_err(|e| format!("Could not prepare installer staging file: {e}"))?;
        let res = stream_host_inner(&host, &path_q, limit, true, 300, |len_hint, chunk| {
            if let Some(total) = len_hint {
                total_expected = Some(total);
            }
            if downloaded + chunk.len() as u64 > limit {
                return Err("Update installer exceeds maximum allowed size.".into());
            }
            out.write_all(chunk)
                .map_err(|e| format!("Could not write update installer: {e}"))?;
            downloaded += chunk.len() as u64;
            on_progress(downloaded, total_expected);
            Ok(())
        });
        match res {
            Ok(Ok(())) => {
                out.sync_all().map_err(|e| e.to_string())?;
                return Ok(());
            }
            Ok(Err(location)) => {
                drop(out);
                let _ = std::fs::remove_file(part_path);
                current = current
                    .join(&location)
                    .map_err(|_| "Unsupported update redirect URL.".to_string())?;
            }
            Err(err) => {
                drop(out);
                let _ = std::fs::remove_file(part_path);
                return Err(err);
            }
        }
    }
    Err("Too many redirects while downloading update.".into())
}

fn request_host_bytes_inner(
    hostname: &str,
    path: &str,
    limit: usize,
    allow_redirects: bool,
) -> Result<Result<Vec<u8>, String>, String> {
    let mut body = Vec::new();
    match stream_host_inner(hostname, path, limit as u64, allow_redirects, 20, |_, chunk| {
        if body.len() + chunk.len() > limit {
            return Err("The service returned too much data.".into());
        }
        body.extend_from_slice(chunk);
        Ok(())
    })? {
        Ok(()) => Ok(Ok(body)),
        Err(location) => Ok(Err(location)),
    }
}

fn stream_host_inner(
    hostname: &str,
    path: &str,
    limit: u64,
    allow_redirects: bool,
    timeout_secs: u64,
    mut on_chunk: impl FnMut(Option<u64>, &[u8]) -> Result<(), String>,
) -> Result<Result<(), String>, String> {
    let started = std::time::Instant::now();
    let agent = wide("Orbit");
    let host = wide(hostname);
    let method = wide("GET");
    let path = wide(path);
    // WinHTTP validates TLS certificates. The host and HTTPS port are fixed.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 5000, 10000, 15000, 30000) == 0 {
            return Err(network_error());
        }
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const disabled).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(network_error());
        }
        let mut status = 0u32;
        let mut size = 4u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
        {
            return Err(network_error());
        }
        if allow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut loc_buf = [0u16; 2048];
            let mut loc_bytes = (loc_buf.len() * 2) as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                loc_buf.as_mut_ptr().cast(),
                &mut loc_bytes,
                null_mut(),
            ) != 0
            {
                let loc_len = (loc_bytes as usize / 2).min(loc_buf.len());
                let next = String::from_utf16_lossy(&loc_buf[..loc_len])
                    .trim_end_matches('\0')
                    .to_owned();
                return Ok(Err(next));
            }
        }
        match status {
            200 => {}
            401 | 403 => return Err(
                "Steam denied access. Check your Web API key and Friends List privacy settings."
                    .into(),
            ),
            429 => {
                return Err("Steam is rate limiting requests. Wait a minute and try again.".into());
            }
            _ => return Err("The service is unavailable. Try again later.".into()),
        }
        let mut len_buf = [0u16; 64];
        let mut len_bytes = (len_buf.len() * 2) as u32;
        let expected_len = if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH,
            null(),
            len_buf.as_mut_ptr().cast(),
            &mut len_bytes,
            null_mut(),
        ) != 0
        {
            let chars = (len_bytes as usize / 2).min(len_buf.len());
            String::from_utf16_lossy(&len_buf[..chars])
                .trim_end_matches('\0')
                .trim()
                .parse::<u64>()
                .ok()
        } else {
            None
        };
        if let Some(len) = expected_len
            && len > limit
        {
            return Err("The service returned too much data.".into());
        }
        let mut read_total: u64 = 0;
        let mut buffer = [0u8; 32_768];
        loop {
            if started.elapsed().as_secs() >= timeout_secs {
                return Err(network_error());
            }
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(network_error());
            }
            if read == 0 {
                break;
            }
            read_total += read as u64;
            if read_total > limit {
                return Err("The service returned too much data.".into());
            }
            on_chunk(expected_len, &buffer[..read as usize])?;
        }
        Ok(Ok(()))
    }
}

pub fn deals(country: &str) -> Result<Value, String> {
    if !["US", "GB", "CA", "AU", "DE", "JP"].contains(&country) {
        return Err("Choose a supported store region.".into());
    }
    let data = request(
        "store.steampowered.com",
        &format!("/api/featuredcategories/?cc={country}&l=english"),
    )?;
    let now = orbit_core::history::now_millis();
    let games:Vec<_>=data["specials"]["items"].as_array().into_iter().flatten()
 .filter(|row|row["type"]==0&&row["discount_percent"].as_u64().is_some_and(|n|n>0)&&row["id"].as_u64().is_some())
 .take(8).map(|row|json!({
  "id":row["id"].as_u64().unwrap().to_string(),"title":row["name"],"discount":row["discount_percent"],
  "original":row["original_price"],"price":row["final_price"],"currency":row["currency"],
  "image":row["header_image"],"expiresAt":row["discount_expiration"].as_f64().filter(|n|*n>0.0).map(|n|n*1000.0)
 })).collect();
    Ok(json!({"games":games,"country":country,"checkedAt":now}))
}

pub fn store_app(app: u32) -> Result<Value, String> {
    let data = request(
        "store.steampowered.com",
        &format!("/api/appdetails?appids={app}&l=english"),
    )?;
    let row = &data[app.to_string()];
    if row["success"] != true || row["data"]["steam_appid"].as_u64() != Some(app as u64) {
        return Err("Steam has no matching store information.".into());
    }
    Ok(row["data"].clone())
}
pub fn metadata(data: &Value) -> Value {
    let categories: Vec<_> = data["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_u64())
        .collect();
    let genres: Vec<_> = data["genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["description"].as_str())
        .take(20)
        .collect();
    json!({"genres":genres,"controller":if categories.iter().any(|id|[18,28].contains(id)){Some(true)}else{None},
 "multiplayer":if categories.iter().any(|id|[1,9,27,36,37,38].contains(id)){Some(true)}else{None},
 "checkedAt":orbit_core::history::now_millis(),"source":"Steam Store"})
}
pub fn requirements(data: &Value, pc: Value) -> Value {
    fn clean_lines(raw: &str) -> String {
        let br_re = regex::Regex::new(r"(?i)<\s*br\s*/?\s*>|</li>").unwrap();
        let replaced = br_re.replace_all(raw, "\n");
        let stripped = regex::Regex::new(r"<[^>]*>").unwrap().replace_all(&replaced, "");
        stripped
            .replace("&nbsp;", " ")
            .replace("&amp;", "&")
            .replace("&#39;", "'")
            .replace("&apos;", "'")
            .replace("&quot;", "\"")
            .trim()
            .chars()
            .take(12_000)
            .collect()
    }
    fn parse_section(html: &str) -> Vec<(&'static str, String)> {
        let lines = clean_lines(html);
        let extract = |label_re: &str| -> String {
            let re = regex::Regex::new(&format!(r"(?im)(?:^|\n)\s*(?:{})\s*\*?\s*:\s*([^\n]+)", label_re)).unwrap();
            re.captures(&lines)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_owned())
                .unwrap_or_default()
        };
        vec![
            ("os", extract("OS")),
            ("cpu", extract("Processor")),
            ("ram", extract("Memory")),
            ("gpu", extract("Graphics")),
            ("storage", extract("Storage|Hard Drive")),
            ("directx", extract("DirectX")),
        ]
    }
    fn parse_gb(v: &str) -> Option<f64> {
        let caps = regex::Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s*(GB|MB|TB)\b").ok()?.captures(v)?;
        let num: f64 = caps[1].replace(',', ".").parse().ok()?;
        Some(match &caps[2].to_ascii_uppercase()[..] {
            "GB" => num,
            "MB" => num / 1024.0,
            "TB" => num * 1024.0,
            _ => return None,
        })
    }
    fn norm_model(s: &str) -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    }
    let compare = |html: &str| -> Vec<Value> {
        let gpus = pc["gpu"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" / "))
            .unwrap_or_default();
        parse_section(html)
            .into_iter()
            .map(|(key, required)| {
                let actual = match key {
                    "os" => pc["os"].as_str().unwrap_or("").to_owned(),
                    "cpu" => pc["cpu"].as_str().unwrap_or("").to_owned(),
                    "ram" => pc["ramGB"].as_f64().map(|n| format!("{n:.1} GB")).unwrap_or_default(),
                    "gpu" => gpus.clone(),
                    "storage" => pc["freeGB"].as_f64().map(|n| format!("{n:.1} GB free")).unwrap_or_default(),
                    _ => String::new(),
                };
                let status = if required.is_empty() {
                    "Not listed"
                } else if matches!(key, "ram" | "storage") {
                    let need = parse_gb(&required);
                    let have = if key == "ram" { pc["ramGB"].as_f64() } else { pc["freeGB"].as_f64() };
                    match (need, have) {
                        (Some(n), Some(h)) if h.is_finite() => if h >= n { "Meets" } else { "Below" },
                        _ => "Review",
                    }
                } else if matches!(key, "cpu" | "gpu") {
                    let nr = norm_model(&required);
                    let na = norm_model(&actual);
                    if nr.len() > 5 && na.contains(&nr) {
                        "Matches listed model"
                    } else {
                        "Review"
                    }
                } else {
                    "Review"
                };
                json!({
                    "key": key,
                    "required": required,
                    "actual": if actual.is_empty() { "Unavailable".to_owned() } else { actual },
                    "status": status,
                })
            })
            .collect()
    };
    let min_html = data["pc_requirements"]["minimum"].as_str().unwrap_or("");
    let rec_html = data["pc_requirements"]["recommended"].as_str().unwrap_or("");
    json!({
        "pc": pc,
        "checkedAt": orbit_core::history::now_millis(),
        "minimum": compare(min_html),
        "recommended": compare(rec_html),
        "notes": { "minimum": clean_lines(min_html), "recommended": clean_lines(rec_html) },
        "windows": data["platforms"]["windows"] != false
    })
}
