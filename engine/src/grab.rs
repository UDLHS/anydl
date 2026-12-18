//! Site grabber (like IDM's): start at a page, follow its links page by page
//! up to a depth, and collect every file of the wanted types on the way.
//!
//! Pages are only followed on the start site (when `same_site`); files are
//! collected from anywhere they're linked (sites often keep them on a CDN).

use anyhow::{bail, Result};
use futures_util::{stream, StreamExt};
use reqwest::Client;
use serde::Serialize;
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        Mutex,
    },
    time::Duration,
};
use url::Url;

#[derive(Clone, Debug)]
pub struct GrabOpts {
    pub start: String,
    /// 0 = only the start page; 1 = also the pages it links to; ...
    pub depth: u32,
    /// Follow pages only on the start site.
    pub same_site: bool,
    /// Only follow pages under the start page's folder.
    pub same_folder: bool,
    /// Wanted file extensions, lower case, no dot ("pdf", "zip").
    pub exts: Vec<String>,
    /// Stop after reading this many pages.
    pub max_pages: usize,
}

#[derive(Serialize, Clone, Debug)]
pub struct GrabFile {
    pub url: String,
    pub ext: String,
    /// The page it was found on.
    pub page: String,
}

/// Live numbers for the window, and the stop switch.
#[derive(Default)]
pub struct Progress {
    pub pages: AtomicUsize,
    pub waiting: AtomicUsize,
    pub files: AtomicUsize,
    pub current: Mutex<String>,
    pub stop: AtomicBool,
}

/// Endings of links that are pages, not files or page parts.
const PAGE_EXTS: [&str; 10] = ["", "html", "htm", "php", "asp", "aspx", "jsp", "shtml", "cfm", "xhtml"];
/// Links that do something rather than show a page.
const SKIP: [&str; 8] = ["logout", "signout", "sign-out", "log-out", "/login", "/signin", "/cart", "javascript:"];
/// Reading many pages at once is rude to small sites.
const AT_ONCE: usize = 4;

fn host_key(u: &Url) -> String {
    u.host_str().unwrap_or("").trim_start_matches("www.").to_ascii_lowercase()
}

/// The values of href="..." attributes: the links a person can follow.
fn hrefs(html: &str) -> HashSet<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = HashSet::new();
    let mut i = 0;
    while let Some(off) = lower[i..].find("href") {
        let mut j = i + off + 4;
        i = j;
        let b = lower.as_bytes();
        while j < b.len() && b[j] == b' ' {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            continue;
        }
        j += 1;
        while j < b.len() && b[j] == b' ' {
            j += 1;
        }
        let Some(&q) = b.get(j) else { break };
        if q != b'"' && q != b'\'' {
            continue;
        }
        if let Some(end) = html[j + 1..].find(q as char) {
            out.insert(html[j + 1..j + 1 + end].replace("&amp;", "&").trim().to_string());
        }
    }
    out
}

fn clean(mut u: Url) -> Url {
    u.set_fragment(None);
    u
}

/// Reads one page. None when it isn't HTML (or failed).
async fn fetch(client: &Client, u: &Url) -> Option<(Url, String)> {
    let resp = tokio::time::timeout(Duration::from_secs(20), client.get(u.clone()).send()).await.ok()?.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !ct.is_empty() && !ct.contains("html") {
        return None;
    }
    if resp.content_length().is_some_and(|l| l > 8 << 20) {
        return None;
    }
    let base = resp.url().clone();
    let html = tokio::time::timeout(Duration::from_secs(30), resp.text()).await.ok()?.ok()?;
    Some((base, html))
}

pub async fn grab(client: &Client, o: &GrabOpts, p: &Progress) -> Result<Vec<GrabFile>> {
    let start = Url::parse(o.start.trim()).or_else(|_| Url::parse(&format!("https://{}", o.start.trim())))?;
    if !matches!(start.scheme(), "http" | "https") {
        bail!("the start address must be a web page (http or https)");
    }
    // "This site" is where the start page really is (after redirects).
    let scope_of = |u: &Url| {
        let path = u.path();
        (host_key(u), path[..path.rfind('/').map(|i| i + 1).unwrap_or(path.len())].to_string())
    };
    let (mut site, mut folder) = scope_of(&start);
    let in_scope = |u: &Url, site: &str, folder: &str| {
        (!o.same_site || host_key(u) == site) && (!o.same_folder || (host_key(u) == site && u.path().starts_with(folder)))
    };

    let mut seen: HashSet<String> = HashSet::from([clean(start.clone()).to_string()]);
    let mut got: HashSet<String> = HashSet::new();
    let mut files = Vec::new();
    let mut level = vec![clean(start)];

    for d in 0..=o.depth {
        if level.is_empty() || p.stop.load(SeqCst) {
            break;
        }
        // Don't read more pages than allowed in total.
        let room = o.max_pages.saturating_sub(p.pages.load(SeqCst));
        level.truncate(room);
        p.waiting.store(level.len(), SeqCst);
        let pages: Vec<_> = stream::iter(level.drain(..))
            .map(|u| async move {
                if p.stop.load(SeqCst) {
                    return None;
                }
                *p.current.lock().unwrap() = u.to_string();
                let r = fetch(client, &u).await;
                p.pages.fetch_add(1, SeqCst);
                p.waiting.fetch_sub(1, SeqCst);
                r
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;

        let mut next = Vec::new();
        if d == 0 {
            match pages.first() {
                Some(Some((base, _))) => (site, folder) = scope_of(base),
                _ => bail!("couldn't open the start page"),
            }
        }
        for (base, html) in pages.into_iter().flatten() {
            let links = hrefs(&html);
            for c in crate::scan::candidates(&html) {
                if SKIP.iter().any(|s| c.to_ascii_lowercase().contains(s)) {
                    continue;
                }
                let Ok(u) = base.join(&c) else { continue };
                if !matches!(u.scheme(), "http" | "https") {
                    continue;
                }
                let u = clean(u);
                let ext = crate::scan::ext_of(&u);
                if o.exts.iter().any(|e| *e == ext) {
                    if got.insert(u.to_string()) {
                        files.push(GrabFile { url: u.to_string(), ext, page: base.to_string() });
                        p.files.fetch_add(1, SeqCst);
                    }
                } else if d < o.depth
                    && links.contains(c.trim())
                    && PAGE_EXTS.contains(&ext.as_str())
                    && in_scope(&u, &site, &folder)
                    && seen.insert(u.to_string())
                {
                    next.push(u);
                }
            }
        }
        level = next;
    }
    p.waiting.store(0, SeqCst);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_links_are_kept_apart_from_files() {
        let u = Url::parse("https://x.org/a/b.pdf").unwrap();
        assert_eq!(crate::scan::ext_of(&u), "pdf");
        let u = Url::parse("https://x.org/a/").unwrap();
        assert!(PAGE_EXTS.contains(&crate::scan::ext_of(&u).as_str()));
        assert_eq!(host_key(&Url::parse("https://www.X.org/").unwrap()), "x.org");
    }

    #[test]
    fn follows_only_real_links() {
        let h = hrefs(r#"<a class="nav" HREF="/lectures/">L</a> <link href='style.css'> <div data-x="notes">"#);
        assert!(h.contains("/lectures/") && h.contains("style.css"));
        assert!(!h.contains("nav") && !h.contains("notes"));
    }
}
