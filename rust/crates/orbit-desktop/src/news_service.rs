//! Steam News shelf/reader, BBCode/HTML article formatting, image caching, Roblox/Store/Game icons.
use crate::public_services;
use base64::Engine;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const NEWS_TTL_MS: u128 = 30 * 60 * 1000;
const ICON_TTL_MS: u128 = 5 * 60 * 1000;
const MAX_NEWS_GAMES: usize = 32;
const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_ICONS: usize = 256;

const ALLOWED_STEAM_CDNS: &[&str] = &[
    "clan.akamai.steamstatic.com",
    "clan.fastly.steamstatic.com",
    "cdn.akamai.steamstatic.com",
    "cdn.cloudflare.steamstatic.com",
    "shared.akamai.steamstatic.com",
    "shared.fastly.steamstatic.com",
    "images.steamusercontent.com",
];

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct CachedPost {
    pub id: String,
    pub title: String,
    pub url: String,
    pub summary: String,
    pub raw_content: String,
    pub banner: Option<String>,
    pub author: String,
    pub feed: String,
    pub date: Option<f64>,
    pub images: Vec<String>,
    pub links: Vec<String>,
}

impl CachedPost {
    fn summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "url": self.url,
            "summary": self.summary,
            "banner": self.banner,
            "author": self.author,
            "feed": self.feed,
            "date": self.date,
        })
    }
}

#[derive(Clone)]
struct CachedFeed {
    checked_at: u128,
    posts: Vec<CachedPost>,
}

pub struct NewsService {
    feeds: Mutex<HashMap<u32, CachedFeed>>,
    deal_images: Mutex<HashMap<String, String>>,
    roblox_icons: Mutex<HashMap<String, (u128, Option<String>)>>,
    image_data_urls: Mutex<HashMap<String, (u128, String)>>,
}

impl Default for NewsService {
    fn default() -> Self {
        Self {
            feeds: Mutex::new(HashMap::new()),
            deal_images: Mutex::new(HashMap::new()),
            roblox_icons: Mutex::new(HashMap::new()),
            image_data_urls: Mutex::new(HashMap::new()),
        }
    }
}

fn plain_text(value: &str, max: usize) -> String {
    static SCRIPT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*>.*?</script>").unwrap());
    static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static BBCODE_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\[/?(?:b|i|u|h[1-6]|list|olist|\*|url|img|previewyoutube|table|tr|td|th|quote|code|spoiler)(?:=[^\]]*)?\]",
        )
        .unwrap()
    });
    let s = SCRIPT_RE.replace_all(value, "");
    let s = TAG_RE.replace_all(&s, " ");
    let s = BBCODE_RE.replace_all(&s, " ");
    let decoded = decode_entities(&s);
    decoded
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    static ENT_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)&(?:amp|lt|gt|quot|apos|#39|nbsp|#\d{1,7}|#x[a-f0-9]{1,6});").unwrap()
    });
    ENT_RE
        .replace_all(s, |caps: &regex::Captures| {
            let e = &caps[0];
            match e.to_ascii_lowercase().as_str() {
                "&amp;" => "&".to_owned(),
                "&lt;" => "<".to_owned(),
                "&gt;" => ">".to_owned(),
                "&quot;" => "\"".to_owned(),
                "&apos;" | "&#39;" => "'".to_owned(),
                "&nbsp;" => " ".to_owned(),
                low => {
                    let code = if let Some(hex) = low.strip_prefix("&#x") {
                        u32::from_str_radix(hex.trim_end_matches(';'), 16).ok()
                    } else if let Some(dec) = low.strip_prefix("&#") {
                        dec.trim_end_matches(';').parse::<u32>().ok()
                    } else {
                        None
                    };
                    code.and_then(|c| if c > 0 { char::from_u32(c) } else { None })
                        .map(|ch| ch.to_string())
                        .unwrap_or_default()
                }
            }
        })
        .into_owned()
}

fn safe_post_url(raw: &str) -> Option<String> {
    let url = tauri::Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if matches!(host.as_str(), "steamcommunity.com" | "store.steampowered.com") {
        return Some(url.to_string());
    }
    if host == "steamstore-a.akamaihd.net" {
        static EXT_RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^/news/externalpost/(steam_community_announcements|steam_updates)/\d+$")
                .unwrap()
        });
        if EXT_RE.is_match(url.path()) {
            return Some(url.to_string());
        }
    }
    None
}

fn safe_public_web_link(raw: &str, base: Option<&str>) -> Option<String> {
    let decoded = decode_entities(raw).trim().to_owned();
    if decoded.is_empty() {
        return None;
    }
    let url = match base.and_then(|b| tauri::Url::parse(b).ok()) {
        Some(base_url) => base_url.join(&decoded).ok()?,
        None => tauri::Url::parse(&decoded).ok()?,
    };
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let host = url.host_str()?.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
        || ["localhost", "local", "internal", "test", "invalid"]
            .iter()
            .any(|tld| host == *tld || host.ends_with(&format!(".{tld}")))
    {
        return None;
    }
    Some(url.to_string())
}

fn expand_steam_clan_img(raw: &str) -> String {
    raw.trim()
        .replace("{STEAM_CLAN_IMAGE}/", "https://clan.akamai.steamstatic.com/images/")
        .replace("{STEAM_CLAN_LOC_IMAGE}/", "https://clan.akamai.steamstatic.com/images/")
        .replace("&amp;", "&")
}

fn safe_steam_cdn_image(raw: &str) -> Option<String> {
    let expanded = expand_steam_clan_img(raw);
    let url = tauri::Url::parse(&expanded).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    ALLOWED_STEAM_CDNS
        .contains(&host.as_str())
        .then(|| url.to_string())
}

fn extract_news_banner(contents: &str) -> Option<String> {
    static IMG_CANDIDATE_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?is)\[img\](.*?)\[/img\]|\[img\s+src=["']([^"']+)["']\]|<img\b[^>]*\bsrc=["']([^"']+)["']"#,
        )
        .unwrap()
    });
    let capped: String = contents.chars().take(200_000).collect();
    for caps in IMG_CANDIDATE_RE.captures_iter(&capped) {
        let candidate = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        if let Some(url) = safe_steam_cdn_image(candidate) {
            return Some(url);
        }
    }
    None
}

fn safe_article_image_url(raw: &str, base: Option<&str>) -> Option<String> {
    let expanded = expand_steam_clan_img(&decode_entities(raw));
    if let Some(cdn) = safe_steam_cdn_image(&expanded) {
        return Some(cdn);
    }
    safe_public_web_link(&expanded, base).filter(|u| u.starts_with("https://"))
}

fn html_attr(tag: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(
        r#"(?i)\b{}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#,
        regex::escape(name)
    ))
    .ok()?;
    let caps = re.captures(tag)?;
    caps.get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str().to_owned())
}

fn strip_label(text: &str) -> String {
    static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static BB_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[/?[a-z][^\]\n]*\]").unwrap());
    let a = HTML_TAG.replace_all(text, "");
    let b = BB_TAG.replace_all(&a, "");
    decode_entities(&b)
}

fn render_lists(escaped_text: &str) -> String {
    static LIST_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[(/?)(list|olist|\*)(?:=([^\]\n]{0,30}))?\]").unwrap());
    struct Frame {
        name: String,
        tag: &'static str,
        item: bool,
    }
    let mut stack: Vec<Frame> = Vec::new();
    let mut out = String::with_capacity(escaped_text.len());
    let mut offset = 0usize;
    let push_content = |chunk: &str, stack: &mut Vec<Frame>, out: &mut String| {
        if let Some(top) = stack.last_mut()
            && !top.item
        {
            if chunk.trim().is_empty() {
                return;
            }
            out.push_str("<li>");
            top.item = true;
        }
        out.push_str(chunk);
    };
    let close_top = |stack: &mut Vec<Frame>, out: &mut String| {
        if let Some(row) = stack.pop() {
            if row.item {
                out.push_str("</li>");
            }
            out.push_str("</");
            out.push_str(row.tag);
            out.push('>');
        }
    };

    for m in LIST_RE.captures_iter(escaped_text) {
        let full = m.get(0).unwrap();
        push_content(&escaped_text[offset..full.start()], &mut stack, &mut out);
        offset = full.end();
        let closing = !m.get(1).unwrap().as_str().is_empty();
        let name = m.get(2).unwrap().as_str().to_ascii_lowercase();
        let has_arg = m.get(3).is_some();
        if name == "*" {
            if closing {
                if let Some(top) = stack.last_mut()
                    && top.item
                {
                    out.push_str("</li>");
                    top.item = false;
                }
                continue;
            }
            if stack.is_empty() {
                out.push_str("<ul>");
                stack.push(Frame { name: "list".into(), tag: "ul", item: false });
            }
            if let Some(top) = stack.last_mut() {
                if top.item {
                    out.push_str("</li>");
                }
                out.push_str("<li>");
                top.item = true;
            }
        } else if closing {
            if let Some(idx) = stack.iter().rposition(|row| row.name == name) {
                while stack.len() > idx {
                    close_top(&mut stack, &mut out);
                }
            }
        } else if stack.len() < 32 {
            if let Some(top) = stack.last_mut()
                && !top.item
            {
                out.push_str("<li>");
                top.item = true;
            }
            let tag = if name == "olist" || has_arg { "ol" } else { "ul" };
            out.push('<');
            out.push_str(tag);
            out.push('>');
            stack.push(Frame { name, tag, item: false });
        }
    }
    push_content(&escaped_text[offset..], &mut stack, &mut out);
    while !stack.is_empty() {
        close_top(&mut stack, &mut out);
    }
    out
}

pub fn format_article(contents: &str, base_url: Option<&str>) -> (String, Vec<String>, Vec<String>) {
    let mut images: Vec<String> = Vec::new();
    let mut links: Vec<String> = Vec::new();
    let mut tokens: Vec<String> = Vec::new();

    let push_token = |tokens: &mut Vec<String>, html: String| -> String {
        let idx = tokens.len();
        tokens.push(html);
        format!("\u{E000}{idx}\u{E001}")
    };

    let make_link = |dest: &str, copy: &str, links: &mut Vec<String>, tokens: &mut Vec<String>| -> String {
        let label_txt = strip_label(copy);
        if let Some(url) = safe_public_web_link(dest, base_url)
            && links.len() < 128
        {
            let index = links.len();
            links.push(url.clone());
            let shown = if label_txt.is_empty() { url.as_str() } else { label_txt.as_str() };
            let tok = push_token(
                tokens,
                format!(
                    "<a href=\"{}\" data-article-link=\"{}\" rel=\"noopener noreferrer\">{}</a>",
                    html_escape(&url),
                    index,
                    html_escape(shown)
                ),
            );
            format!(" {tok} ")
        } else {
            html_escape(&label_txt)
        }
    };

    let make_image = |src: &str, alt: &str, images: &mut Vec<String>, tokens: &mut Vec<String>| -> String {
        let Some(url) = safe_article_image_url(src, base_url) else {
            return String::new();
        };
        if images.len() >= 24 {
            return String::new();
        }
        let index = images.len();
        images.push(url);
        let alt_clean = strip_label(alt);
        push_token(
            tokens,
            format!(
                "<figure><img data-article-image=\"{}\" alt=\"{}\" loading=\"lazy\" decoding=\"async\"><figcaption hidden>Image unavailable. Open the article in your browser to view it.</figcaption></figure>",
                index,
                html_escape(if alt_clean.is_empty() { "Article image" } else { &alt_clean })
            ),
        )
    };

    static STRIP_BAD_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<(script|style|iframe|object)\b[^>]*>.*?</(?:script|style|iframe|object)>").unwrap()
    });
    static IMG_HTML_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    static A_HTML_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<a\b([^>]*)>(.*?)</a>").unwrap());
    static BB_IMG_ATTR_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)\[img\s+src\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\]\s]+))\s*\](?:\[/img\])?"#)
            .unwrap()
    });
    static BB_IMG_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)\[img\](.*?)\[/img\]").unwrap());
    static BB_URL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)\[url(?:=([^\]]*))?\](.*?)\[/url\]").unwrap());
    static BLOCK_HTML_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)<(/?)(ul|ol|li|h[1-6]|strong|em|b|i)\b[^>]*>").unwrap()
    });
    static BREAK_HTML_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</?(?:p|div|br|figure)\b[^>]*>").unwrap());
    static ANY_HTML_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static P_BB_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[/?p\]").unwrap());
    static BULL_ENT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)&(?:bull|#8226|#x2022);").unwrap());
    static BULL_AFTER_ITEM_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\[\*\]\s*)[•●▪]\s*").unwrap());
    static BULL_LINE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([^\n])([•●▪])").unwrap());
    static BULL_BLOCK_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|\n)((?:[ \t]*[•●▪][^\n]*(?:\n+|$))+)").unwrap());
    static BARE_URL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?i)https?://[^\\s<>\\[\\]\u{E000}\u{E001}]+").unwrap());

    let mut text: String = contents.chars().take(200_000).collect();
    text = text.replace(['\u{E000}', '\u{E001}'], "");
    text = STRIP_BAD_RE.replace_all(&text, "").into_owned();
    text = IMG_HTML_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let tag = &caps[0];
            let src = html_attr(tag, "src").unwrap_or_default();
            let alt = html_attr(tag, "alt").unwrap_or_else(|| "Article image".into());
            make_image(&src, &alt, &mut images, &mut tokens)
        })
        .into_owned();
    text = A_HTML_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let href = html_attr(&caps[1], "href").unwrap_or_default();
            make_link(&href, &caps[2], &mut links, &mut tokens)
        })
        .into_owned();
    text = BB_IMG_ATTR_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let src = caps
                .get(1)
                .or_else(|| caps.get(2))
                .or_else(|| caps.get(3))
                .map(|m| m.as_str())
                .unwrap_or("");
            make_image(src, "Article image", &mut images, &mut tokens)
        })
        .into_owned();
    text = BB_IMG_RE
        .replace_all(&text, |caps: &regex::Captures| {
            make_image(&caps[1], "Article image", &mut images, &mut tokens)
        })
        .into_owned();
    text = BB_URL_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let copy = &caps[2];
            let dest = caps
                .get(1)
                .map(|m| m.as_str().trim().trim_matches(|c| c == '"' || c == '\'').to_owned())
                .unwrap_or_else(|| strip_label(copy));
            make_link(&dest, copy, &mut links, &mut tokens)
        })
        .into_owned();
    text = BLOCK_HTML_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let end = &caps[1];
            let name = caps[2].to_ascii_lowercase();
            let mapped = match name.as_str() {
                "ul" => "list",
                "ol" => "olist",
                "li" => "*",
                "strong" => "b",
                "em" => "i",
                other => other,
            };
            format!("[{end}{mapped}]")
        })
        .into_owned();
    text = BREAK_HTML_RE.replace_all(&text, "\n").into_owned();
    text = ANY_HTML_RE.replace_all(&text, "").into_owned();
    text = P_BB_RE.replace_all(&text, "\n").into_owned();
    text = text.replace("\r\n", "\n").replace('\r', "\n");
    text = BULL_ENT_RE.replace_all(&text, "•").into_owned();
    text = BULL_AFTER_ITEM_RE.replace_all(&text, "$1").into_owned();
    text = BULL_LINE_RE.replace_all(&text, "$1\n$2").into_owned();
    text = BULL_BLOCK_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let items: String = caps[2]
                .split(['•', '●', '▪'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("[*]{s}[/*]"))
                .collect();
            format!("{}[list]{items}[/list]\n", &caps[1])
        })
        .into_owned();
    text = BARE_URL_RE
        .replace_all(&text, |caps: &regex::Captures| {
            let raw = &caps[0];
            let trimmed = raw.trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | '}'));
            let tail = &raw[trimmed.len()..];
            format!("{}{tail}", make_link(trimmed, trimmed, &mut links, &mut tokens))
        })
        .into_owned();

    let escaped = html_escape(&decode_entities(&text));
    let mut rendered = render_lists(&escaped);

    static OPEN_INLINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[(h[1-6]|b|i|u|strike|quote|code)\]").unwrap());
    static CLOSE_INLINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[/(h[1-6]|b|i|u|strike|quote|code)\]").unwrap());
    static REMAIN_BB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[/?[a-z][^\]\n]{0,400}\]").unwrap());
    static BR_OPEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(<(?:ul|ol)>|</li>)(?:\s*<br>\s*)+").unwrap());
    static BR_CLOSE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:<br>\s*)+(</(?:li|ul|ol)>)").unwrap());
    static TOKEN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("\u{E000}(\\d+)\u{E001}").unwrap());
    static BR_AFTER_BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(</(?:h2|ul|ol|blockquote|pre)>)(?:\s*<br>\s*)+").unwrap());
    static BR_BEFORE_BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:<br>\s*)+(<(?:h2|ul|ol|blockquote|pre)>)").unwrap());

    let map_tag = |tag: &str| match tag.to_ascii_lowercase().as_str() {
        "b" => "strong",
        "i" => "em",
        "u" => "u",
        "strike" => "s",
        "quote" => "blockquote",
        "code" => "pre",
        _ => "h2",
    };
    rendered = OPEN_INLINE
        .replace_all(&rendered, |c: &regex::Captures| format!("<{}>", map_tag(&c[1])))
        .into_owned();
    rendered = CLOSE_INLINE
        .replace_all(&rendered, |c: &regex::Captures| format!("</{}>", map_tag(&c[1])))
        .into_owned();
    rendered = REMAIN_BB.replace_all(&rendered, "").into_owned();
    rendered = rendered.replace('\n', "<br>");
    rendered = BR_OPEN.replace_all(&rendered, "$1").into_owned();
    rendered = BR_CLOSE.replace_all(&rendered, "$1").into_owned();
    for _ in 0..4 {
        if !rendered.contains('\u{E000}') {
            break;
        }
        rendered = TOKEN_RE
            .replace_all(&rendered, |c: &regex::Captures| {
                c[1].parse::<usize>()
                    .ok()
                    .and_then(|idx| tokens.get(idx))
                    .cloned()
                    .unwrap_or_default()
            })
            .into_owned();
    }
    rendered = BR_AFTER_BLOCK.replace_all(&rendered, "$1").into_owned();
    rendered = BR_BEFORE_BLOCK.replace_all(&rendered, "$1").into_owned();
    (rendered, images, links)
}

fn game_steam_id(game: &Value) -> Option<u32> {
    game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["source"] == "Steam" || v["equivalentSteamId"].is_string())
        .and_then(|v| {
            if v["source"] == "Steam" {
                v["appId"].as_str()
            } else {
                v["equivalentSteamId"].as_str()
            }
        })
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&id| id > 0)
}

impl NewsService {
    pub fn get_news(
        &self,
        app_id: u32,
        offline: bool,
        refresh: bool,
    ) -> Result<(Vec<CachedPost>, Value), String> {
        let now = now_ms();
        let existing = self
            .feeds
            .lock()
            .ok()
            .and_then(|f| f.get(&app_id).cloned());
        if offline {
            return if let Some(cached) = existing {
                let posts = cached.posts.clone();
                let list: Vec<Value> = posts.iter().map(CachedPost::summary_json).collect();
                Ok((
                    posts,
                    json!({
                        "supported": true,
                        "posts": list,
                        "checkedAt": cached.checked_at as u64,
                        "offline": true,
                        "stale": true,
                    }),
                ))
            } else {
                Ok((
                    Vec::new(),
                    json!({
                        "supported": true,
                        "posts": [],
                        "checkedAt": Value::Null,
                        "offline": true,
                        "stale": false,
                    }),
                ))
            };
        }
        if !refresh
            && let Some(cached) = &existing
            && now.saturating_sub(cached.checked_at) < NEWS_TTL_MS
        {
            let posts = cached.posts.clone();
            let list: Vec<Value> = posts.iter().map(CachedPost::summary_json).collect();
            return Ok((
                posts,
                json!({
                    "supported": true,
                    "posts": list,
                    "checkedAt": cached.checked_at as u64,
                    "offline": false,
                    "stale": false,
                }),
            ));
        }

        let fetched = (|| -> Result<Vec<CachedPost>, String> {
            let data = public_services::request(
                "api.steampowered.com",
                &format!(
                    "/ISteamNews/GetNewsForApp/v2/?appid={app_id}&count=8&maxlength=0&feeds=steam_community_announcements,steam_updates"
                ),
            )?;
            if data["appnews"]["appid"].as_u64() != Some(app_id as u64) {
                return Err("News did not match the selected game.".into());
            }
            let now_f = now as f64;
            let mut seen = HashSet::new();
            let mut posts = Vec::new();
            for row in data["appnews"]["newsitems"].as_array().into_iter().flatten() {
                let feedname = row["feedname"].as_str().unwrap_or("");
                if !matches!(feedname, "steam_community_announcements" | "steam_updates") {
                    continue;
                }
                let Some(url) = row["url"].as_str().and_then(safe_post_url) else {
                    continue;
                };
                if !seen.insert(url.clone()) {
                    continue;
                }
                let title = plain_text(row["title"].as_str().unwrap_or(""), 200);
                if title.is_empty() {
                    continue;
                }
                let raw: String = row["contents"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(200_000)
                    .collect();
                let summary = plain_text(&raw, 800);
                let banner = extract_news_banner(&raw);
                let author = plain_text(row["author"].as_str().unwrap_or(""), 100);
                let feed = plain_text(row["feedlabel"].as_str().unwrap_or(""), 80);
                let date = row["date"]
                    .as_f64()
                    .map(|n| n * 1000.0)
                    .filter(|d| d.is_finite() && *d > 0.0 && *d <= now_f + 86_400_000.0);
                let id: String = row["gid"]
                    .as_str()
                    .unwrap_or(&url)
                    .chars()
                    .take(300)
                    .collect();
                let (_, images, links) = format_article(&raw, Some(&url));
                posts.push(CachedPost {
                    id,
                    title,
                    url,
                    summary,
                    raw_content: raw,
                    banner,
                    author,
                    feed,
                    date,
                    images,
                    links,
                });
            }
            posts.sort_by(|a, b| {
                b.date
                    .unwrap_or(0.0)
                    .total_cmp(&a.date.unwrap_or(0.0))
            });
            posts.truncate(8);
            Ok(posts)
        })();

        match fetched {
            Ok(posts) => {
                let checked = now_ms();
                if let Ok(mut guard) = self.feeds.lock() {
                    if guard.len() >= MAX_NEWS_GAMES {
                        if let Some(oldest) = guard.keys().next().copied() {
                            guard.remove(&oldest);
                        }
                    }
                    guard.insert(
                        app_id,
                        CachedFeed {
                            checked_at: checked,
                            posts: posts.clone(),
                        },
                    );
                }
                let list: Vec<Value> = posts.iter().map(CachedPost::summary_json).collect();
                Ok((
                    posts,
                    json!({
                        "supported": true,
                        "posts": list,
                        "checkedAt": checked as u64,
                        "offline": false,
                        "stale": false,
                    }),
                ))
            }
            Err(err) => {
                if let Some(cached) = existing {
                    let posts = cached.posts.clone();
                    let list: Vec<Value> = posts.iter().map(CachedPost::summary_json).collect();
                    Ok((
                        posts,
                        json!({
                            "supported": true,
                            "posts": list,
                            "checkedAt": cached.checked_at as u64,
                            "offline": false,
                            "stale": true,
                            "error": "Could not refresh. Showing previously loaded announcements.",
                        }),
                    ))
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn open_post(
        &self,
        app_id: u32,
        post_id: &str,
        game_title: &str,
        offline: bool,
    ) -> Result<Value, String> {
        let post = self
            .find_post(app_id, post_id)
            .or_else(|| {
                if !offline {
                    let _ = self.get_news(app_id, false, false);
                    self.find_post(app_id, post_id)
                } else {
                    None
                }
            })
            .ok_or("Refresh game news first.")?;
        let (html, _, _) = format_article(&post.raw_content, Some(&post.url));
        let mut val = post.summary_json();
        val["gameTitle"] = json!(game_title);
        val["article"] = json!({ "html": html });
        Ok(val)
    }

    pub fn find_post(&self, app_id: u32, post_id: &str) -> Option<CachedPost> {
        self.feeds
            .lock()
            .ok()?
            .get(&app_id)?
            .posts
            .iter()
            .find(|p| p.id == post_id)
            .cloned()
    }

    pub fn shelf(&self, games: &[Value], input: &Value, offline: bool) -> Value {
        let followed_mode = input["mode"] == "followed";
        let muted: HashSet<&str> = input["muted"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let followed: HashSet<&str> = input["followed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let muted_apps: HashSet<u32> = if !followed_mode {
            games
                .iter()
                .filter(|g| g["id"].as_str().is_some_and(|id| muted.contains(id)))
                .filter_map(game_steam_id)
                .collect()
        } else {
            HashSet::new()
        };

        let mut candidates: Vec<(&Value, u32)> = games
            .iter()
            .filter_map(|g| {
                if g["kind"] != "game" || g["hidden"] == true {
                    return None;
                }
                let id = g["id"].as_str()?;
                let app_id = game_steam_id(g)?;
                if muted_apps.contains(&app_id) {
                    return None;
                }
                let matches = if followed_mode {
                    followed.contains(id)
                } else {
                    !muted.contains(id)
                };
                matches.then_some((g, app_id))
            })
            .collect();

        candidates.sort_by(|(a, _), (b, _)| {
            let la = a["lastPlayed"].as_f64().unwrap_or(0.0);
            let lb = b["lastPlayed"].as_f64().unwrap_or(0.0);
            lb.total_cmp(&la)
                .then_with(|| (b["favorite"] == true).cmp(&(a["favorite"] == true)))
                .then_with(|| (b["installed"] == true).cmp(&(a["installed"] == true)))
        });

        let mut seen_apps = HashSet::new();
        let mut chosen = Vec::new();
        for (g, app_id) in candidates {
            if seen_apps.insert(app_id) {
                chosen.push((
                    g["id"].as_str().unwrap_or_default().to_owned(),
                    g["title"].as_str().unwrap_or("Game").to_owned(),
                    app_id,
                ));
                if chosen.len() >= 8 {
                    break;
                }
            }
        }

        let mut all_posts = Vec::new();
        for (game_id, game_title, app_id) in chosen {
            if let Ok((posts, meta)) = self.get_news(app_id, offline, false) {
                let stale = meta["stale"] == true;
                for p in posts.into_iter().take(2) {
                    let mut v = p.summary_json();
                    v["gameId"] = json!(game_id);
                    v["gameTitle"] = json!(game_title);
                    v["stale"] = json!(stale);
                    all_posts.push(v);
                }
            }
        }
        all_posts.sort_by(|a, b| {
            b["date"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["date"].as_f64().unwrap_or(0.0))
        });
        all_posts.truncate(12);
        json!({
            "supported": true,
            "posts": all_posts,
            "offline": offline,
        })
    }

    pub fn news_image(&self, app_id: u32, post_id: &str, offline: bool) -> Option<String> {
        let post = self.find_post(app_id, post_id)?;
        if offline {
            return None;
        }
        let mut candidates = Vec::with_capacity(3);
        if let Some(banner) = post.banner {
            candidates.push(banner);
        }
        candidates.push(format!(
            "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg"
        ));
        candidates.push(format!(
            "https://cdn.akamai.steamstatic.com/steam/apps/{app_id}/header.jpg"
        ));
        candidates
            .into_iter()
            .find_map(|url| self.fetch_image_data_url(&url))
    }

    pub fn article_image(&self, app_id: u32, post_id: &str, index: usize, offline: bool) -> Option<String> {
        let post = self.find_post(app_id, post_id)?;
        let url = post.images.get(index)?;
        if offline {
            return None;
        }
        self.fetch_image_data_url(url)
    }

    pub fn article_link(&self, app_id: u32, post_id: &str, index: usize) -> Result<String, String> {
        let post = self
            .find_post(app_id, post_id)
            .ok_or("This article link is no longer available.")?;
        post.links
            .get(index)
            .cloned()
            .ok_or_else(|| "This article link is not supported.".into())
    }

    pub fn record_deals(&self, deals: &Value) {
        let Some(games) = deals["games"].as_array() else {
            return;
        };
        if let Ok(mut map) = self.deal_images.lock() {
            for g in games {
                let Some(id) = g["id"].as_str() else {
                    continue;
                };
                if map.len() >= MAX_ICONS
                    && !map.contains_key(id)
                    && let Some(old) = map.keys().next().cloned()
                {
                    map.remove(&old);
                }
                let url = g["image"]
                    .as_str()
                    .filter(|s| s.starts_with("https://"))
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/header.jpg"));
                map.insert(id.to_owned(), url);
            }
        }
    }

    pub fn store_icon(&self, id: &str, offline: bool) -> Option<String> {
        if offline {
            return None;
        }
        let url = self
            .deal_images
            .lock()
            .ok()
            .and_then(|m| m.get(id).cloned())
            .unwrap_or_else(|| format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/header.jpg"));
        self.fetch_image_data_url(&url)
    }

    pub fn roblox_icon(&self, place_id: &str, offline: bool) -> Option<String> {
        let clean = place_id.trim();
        if offline || clean.is_empty() || clean.len() > 20 || !clean.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let now = now_ms();
        if let Ok(cache) = self.roblox_icons.lock()
            && let Some((at, val)) = cache.get(clean)
            && now.saturating_sub(*at) < ICON_TTL_MS
        {
            return val.clone();
        }
        let fetched = (|| -> Option<String> {
            let uni_bytes = public_services::request_url_bytes(
                &format!("https://apis.roblox.com/universes/v1/places/{clean}/universe"),
                64 * 1024,
            )
            .ok()?;
            let uni_val: Value = serde_json::from_slice(&uni_bytes).ok()?;
            let uid = uni_val["universeId"].as_u64()?;
            if uid == 0 {
                return None;
            }
            let thumb_bytes = public_services::request_url_bytes(
                &format!(
                    "https://thumbnails.roblox.com/v1/games/icons?universeIds={uid}&size=150x150&format=Png&isCircular=false"
                ),
                128 * 1024,
            )
            .ok()?;
            let thumb_val: Value = serde_json::from_slice(&thumb_bytes).ok()?;
            let row = thumb_val["data"]
                .as_array()?
                .iter()
                .find(|r| r["targetId"].as_u64() == Some(uid) && r["state"] == "Completed")?;
            let img_url = row["imageUrl"].as_str()?;
            let parsed = tauri::Url::parse(img_url).ok()?;
            let host = parsed.host_str()?.to_ascii_lowercase();
            if parsed.scheme() != "https"
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.port().is_some()
                || !host.ends_with(".rbxcdn.com")
            {
                return None;
            }
            self.fetch_image_data_url(parsed.as_str())
        })();
        if let Ok(mut cache) = self.roblox_icons.lock() {
            if cache.len() >= MAX_ICONS
                && let Some(old) = cache.keys().next().cloned()
            {
                cache.remove(&old);
            }
            cache.insert(clean.to_owned(), (now, fetched.clone()));
        }
        fetched
    }

    pub fn achievement_image(&self, game: &Value, ach_id: &str, offline: bool) -> Option<String> {
        if offline {
            return None;
        }
        let raw_url = game["achievements"]["items"]
            .as_array()?
            .iter()
            .find(|a| a["id"] == ach_id)
            .and_then(|a| a["image"].as_str())?;
        let url = crate::steam_catalog::normalize_achievement_image_url(raw_url)?;
        if let Some(data_url) = self.fetch_image_data_url(&url) {
            return Some(data_url);
        }
        if let Some(rest) = url.strip_prefix("https://shared.fastly.steamstatic.com/community_assets/images/apps/") {
            let fallback = format!("https://shared.steamstatic.com/community_assets/images/apps/{rest}");
            return self.fetch_image_data_url(&fallback);
        }
        None
    }

    pub fn game_icon(
        &self,
        game: &Value,
        steam_root: Option<&Path>,
        profile_root: &Path,
        offline: bool,
    ) -> Option<String> {
        if let Some(cover) = game["cover"].as_str() {
            if let Some(rest) = cover.strip_prefix("/__orbit_steam_art/")
                && let Some((id, file)) = rest.split_once('/')
                && let Some(root) = steam_root
                && let Some(path) = crate::steam_art_file(root, id, file)
                && let Ok(bytes) = fs::read(&path)
                && let Some(data_url) = encode_image_data_url(&bytes)
            {
                return Some(data_url);
            }
            if let Some(name) = cover.strip_prefix("/__orbit_imported_art/") {
                let art_dir = profile_root.join("imported-artwork");
                if let Ok(canon_dir) = art_dir.canonicalize()
                    && let Ok(canon_file) = art_dir.join(name).canonicalize()
                    && canon_file.starts_with(&canon_dir)
                    && let Ok(bytes) = fs::read(&canon_file)
                    && let Some(data_url) = encode_image_data_url(&bytes)
                {
                    return Some(data_url);
                }
            }
            if cover.starts_with("data:image/") {
                return Some(cover.to_owned());
            }
            if !offline && cover.starts_with("https://") {
                if let Some(data_url) = self.fetch_image_data_url(cover) {
                    return Some(data_url);
                }
            }
        }
        let exe = game["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|v| v["executable"].as_str())?;
        extract_exe_icon_data_url(Path::new(exe))
    }

    pub fn fetch_image_data_url(&self, url: &str) -> Option<String> {
        let now = now_ms();
        if let Ok(cache) = self.image_data_urls.lock()
            && let Some((at, data_url)) = cache.get(url)
            && now.saturating_sub(*at) < ICON_TTL_MS * 6
        {
            return Some(data_url.clone());
        }
        let bytes = public_services::request_url_bytes(url, MAX_IMAGE_BYTES).ok()?;
        let data_url = encode_image_data_url(&bytes)?;
        if let Ok(mut cache) = self.image_data_urls.lock() {
            if cache.len() >= MAX_ICONS
                && let Some(old) = cache.keys().next().cloned()
            {
                cache.remove(&old);
            }
            cache.insert(url.to_owned(), (now, data_url.clone()));
        }
        Some(data_url)
    }
}

pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub fn encode_image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = detect_image_mime(bytes)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{encoded}"))
}

#[cfg(windows)]
fn extract_exe_icon_data_url(exe: &Path) -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, SelectObject,
    };
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    if !exe.is_absolute() || !exe.is_file() {
        return None;
    }
    let path_w: Vec<u16> = exe.to_string_lossy().encode_utf16().chain([0]).collect();
    let mut small = std::ptr::null_mut();
    let count = unsafe {
        ExtractIconExW(
            path_w.as_ptr(),
            0,
            std::ptr::null_mut(),
            &mut small,
            1,
        )
    };
    if count == 0 || small.is_null() {
        return None;
    }
    struct IconGuard(*mut c_void);
    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { DestroyIcon(self.0) };
            }
        }
    }
    let _icon = IconGuard(small);
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(small, &mut info) } == 0 {
        return None;
    }
    let hbm_color = info.hbmColor;
    let hbm_mask = info.hbmMask;
    struct ObjGuard(*mut c_void, *mut c_void);
    impl Drop for ObjGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    DeleteObject(self.0);
                }
                if !self.1.is_null() {
                    DeleteObject(self.1);
                }
            }
        }
    }
    let _bmp_guard = ObjGuard(hbm_color, hbm_mask);
    if hbm_color.is_null() {
        return None;
    }
    let w = 16i32;
    let h = 16i32;
    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return None;
    }
    struct DcGuard(*mut c_void);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            unsafe { DeleteDC(self.0) };
        }
    }
    let _dc = DcGuard(dc);
    let _old = unsafe { SelectObject(dc, hbm_color) };
    let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let rows = unsafe {
        GetDIBits(
            dc,
            hbm_color,
            0,
            h as u32,
            bgra.as_mut_ptr().cast(),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if rows <= 0 {
        return None;
    }
    let mut rgba_rows = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for y in 0..h as usize {
        rgba_rows.push(0u8); // filter type 0
        for x in 0..w as usize {
            let p = (y * w as usize + x) * 4;
            rgba_rows.push(bgra[p + 2]);
            rgba_rows.push(bgra[p + 1]);
            rgba_rows.push(bgra[p]);
            rgba_rows.push(bgra[p + 3]);
        }
    }
    let png = encode_uncompressed_png(w as u32, h as u32, &rgba_rows);
    let encoded = base64::engine::general_purpose::STANDARD.encode(png);
    Some(format!("data:image/png;base64,{encoded}"))
}

#[cfg(not(windows))]
fn extract_exe_icon_data_url(_exe: &Path) -> Option<String> {
    None
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(kind);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
}

fn encode_uncompressed_png(w: u32, h: u32, filtered_rgba: &[u8]) -> Vec<u8> {
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_png_chunk(&mut png, b"IHDR", &ihdr);

    let len = filtered_rgba.len() as u16;
    let mut zlib = Vec::with_capacity(filtered_rgba.len() + 11);
    zlib.extend_from_slice(&[0x78, 0x01, 0x01]);
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(filtered_rgba);
    zlib.extend_from_slice(&adler32(filtered_rgba).to_be_bytes());
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bbcode_images_lists_and_links_safely() {
        let raw = "[h1]Update 1.2[/h1]\n[img]{STEAM_CLAN_IMAGE}/123/banner.jpg[/img]\n[list][*]Added coop[/*][*]Fixed [url=https://example.org/notes]bug[/url][/list]<script>alert(1)</script>";
        let (html, images, links) = format_article(raw, Some("https://store.steampowered.com/news/app/10"));
        assert!(!html.contains("<script"));
        assert!(html.contains("<h2>Update 1.2</h2>"));
        assert!(html.contains("<ul><li>Added coop</li><li>Fixed"));
        assert_eq!(images, ["https://clan.akamai.steamstatic.com/images/123/banner.jpg"]);
        assert_eq!(links, ["https://example.org/notes"]);
    }
}
