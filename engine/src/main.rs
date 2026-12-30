use anydl::{engine, media, probe, resolve, scan, torrent};
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;
use futures_util::StreamExt;
use indicatif::{HumanBytes, MultiProgress, ProgressBar};
use resolve::{extract_links, Kind};
use std::path::PathBuf;

/// Tried in order. Some servers block a fake browser UA (it lacks the other
/// headers a real browser sends); others only serve browsers. The browser
/// extension will later pass the page's real headers and cookies instead.
const USER_AGENTS: [&str; 2] = [
    concat!("anydl/", env!("CARGO_PKG_VERSION")),
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
];

/// anydl: a fast downloader. Paste any link(s).
#[derive(Parser)]
#[command(name = "anydl", version)]
struct Cli {
    /// Links to download. Paste a whole message: every link in it is picked up.
    links: Vec<String>,

    /// Take links from the clipboard (copy, then just run `anydl -c`)
    #[arg(short = 'c', long)]
    clipboard: bool,

    /// Take links from a text file
    #[arg(short = 'i', long)]
    input: Option<PathBuf>,

    /// Folder to save into (default: your Downloads folder)
    #[arg(short = 'o', long)]
    out: Option<PathBuf>,

    /// Files to download at the same time
    #[arg(short = 'j', long, default_value_t = 3)]
    jobs: usize,

    /// Most connections per file
    #[arg(short = 'n', long, default_value_t = 32)]
    max_conns: usize,

    /// Most connections in total, across all files
    #[arg(long, default_value_t = 64)]
    total_conns: usize,

    /// Connections to start with; more are added while speed keeps rising
    #[arg(long, default_value_t = 8)]
    start_conns: usize,

    /// Always use exactly --max-conns connections (no adaptive ramp-up)
    #[arg(long)]
    fixed: bool,

    /// Total speed limit, e.g. 500K, 2M, 1.5M (bytes per second)
    #[arg(long, value_parser = parse_rate)]
    limit: Option<u64>,

    /// Don't spread connections across the server's IP addresses
    #[arg(long)]
    single_ip: bool,

    /// Save under this file name (only with one link)
    #[arg(long)]
    name: Option<String>,

    /// Just show what each link is; don't download
    #[arg(long)]
    info: bool,

    /// Video quality: best (default), 2160, 1440, 1080, 720, 480, 360
    #[arg(short = 'q', long, value_parser = parse_quality)]
    quality: Option<u32>,

    /// Audio only. Optional format: mp3 (default), m4a, best (keep original)
    #[arg(short = 'a', long, num_args = 0..=1, default_missing_value = "mp3",
          value_parser = ["mp3", "m4a", "best"])]
    audio: Option<String>,

    /// Use your browser's logins for sites that need them: firefox, chrome, edge, brave...
    #[arg(long, value_name = "BROWSER")]
    cookies_from_browser: Option<String>,

    /// Use a cookies.txt file for sites that need a login
    #[arg(long, value_name = "FILE")]
    cookies: Option<PathBuf>,

    /// Only these playlist items, e.g. 1-5,8,10-
    #[arg(long, value_name = "SPEC")]
    items: Option<String>,

    /// For a video inside a playlist link, download just that video
    #[arg(long)]
    no_playlist: bool,

    /// On a page with many files, download all of them instead of listing them
    #[arg(long)]
    all: bool,

    /// Site grabber: follow the site's links from this page and list the files
    #[arg(long)]
    grab: bool,

    /// Site grabber: how many links deep to follow (0 = only this page)
    #[arg(long, default_value_t = 1)]
    depth: u32,

    /// Site grabber: file types to collect, e.g. pdf,zip,mp3
    #[arg(long, default_value = "pdf,zip,7z,rar,exe,msi,mp3,mp4,epub,docx,pptx")]
    types: String,

    /// Torrents: ask the router to open a port (UPnP), so more peers can connect
    #[arg(long)]
    upnp: bool,

    /// Install the programs video sites and galleries need (yt-dlp, FFmpeg,
    /// Deno, gallery-dl) from their own release pages, then exit
    #[arg(long)]
    install_tools: bool,
}

async fn install_tools() -> Result<()> {
    use anydl::toolkit;
    let dir = toolkit::managed_dir().context("no folder to install into: set ANYDL_TOOLS")?;
    let all: Vec<&str> = toolkit::TOOLS.iter().map(|t| t.id).collect();
    let found = media::Tools::find();
    for t in &toolkit::TOOLS {
        if !media::Tools::missing(found.as_ref(), &all).contains(&t.id) {
            println!("{}: already installed", t.name);
            continue;
        }
        println!("{} {}  license: {} ({})\n  from {}", t.name, t.version, t.license, t.license_url, t.url);
        let pb = ProgressBar::new(t.size);
        toolkit::install(t, &dir, &toolkit::options(None), &engine::Global::new(64, None), &pb).await?;
        pb.finish_and_clear();
        println!("  SHA-256 checked, installed");
    }
    println!("Tools folder: {}", dir.display());
    Ok(())
}

fn parse_quality(s: &str) -> Result<u32, String> {
    let s = s.trim().to_ascii_lowercase();
    match s.as_str() {
        "best" | "max" => Ok(u32::MAX),
        "4k" => Ok(2160),
        "2k" => Ok(1440),
        _ => s.trim_end_matches('p').parse().map_err(|_| format!("unknown quality '{s}', use e.g. 1080 or 720")),
    }
}

fn parse_rate(s: &str) -> Result<u64, String> {
    let s = s.trim().to_ascii_uppercase();
    let s = s.trim_end_matches("/S").trim_end_matches('B');
    let (num, mult) = match s.chars().last() {
        Some('K') => (&s[..s.len() - 1], 1024.0),
        Some('M') => (&s[..s.len() - 1], 1024.0 * 1024.0),
        Some('G') => (&s[..s.len() - 1], 1024.0 * 1024.0 * 1024.0),
        _ => (s, 1.0),
    };
    num.trim()
        .parse::<f64>()
        .map(|n| (n * mult) as u64)
        .map_err(|_| format!("can't read speed '{s}', use e.g. 500K or 2M"))
}

fn default_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let mut cli = Cli::parse();
    if cli.install_tools {
        return install_tools().await;
    }

    // The media tools run in another folder, so "." must be settled first.
    for path in [&mut cli.out, &mut cli.cookies].into_iter().flatten() {
        *path = std::path::absolute(&*path)?;
    }

    let mut text = cli.links.join("\n");
    if cli.clipboard {
        let clip = arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .context("couldn't read the clipboard")?;
        text.push('\n');
        text.push_str(&clip);
    }
    if let Some(p) = &cli.input {
        text.push('\n');
        text.push_str(&std::fs::read_to_string(p).with_context(|| format!("can't read {}", p.display()))?);
    }
    let mut links = extract_links(&text);
    // Local .torrent files given by path.
    for a in &cli.links {
        if a.to_ascii_lowercase().ends_with(".torrent") && std::path::Path::new(a).is_file() && !links.contains(a) {
            links.push(a.clone());
        }
    }
    if links.is_empty() {
        anyhow::bail!("no links found. Usage: anydl <link>...  or copy links and run: anydl -c");
    }
    if cli.grab {
        let o = anydl::grab::GrabOpts {
            start: links[0].clone(),
            depth: cli.depth,
            same_site: true,
            same_folder: false,
            exts: cli.types.split(',').map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase()).filter(|e| !e.is_empty()).collect(),
            max_pages: 500,
        };
        let client = engine::make_client(USER_AGENTS[0], None)?;
        let p = anydl::grab::Progress::default();
        let t = std::time::Instant::now();
        let files = anydl::grab::grab(&client, &o, &p).await?;
        println!("read {} pages in {:.1}s, found {} files:", p.pages.load(std::sync::atomic::Ordering::SeqCst), t.elapsed().as_secs_f64(), files.len());
        for f in &files {
            println!("  {}", f.url);
        }
        return Ok(());
    }
    if cli.name.is_some() && links.len() > 1 {
        anyhow::bail!("--name only works with a single link");
    }

    let clients = USER_AGENTS
        .iter()
        .map(|ua| Ok((ua.to_string(), engine::make_client(ua, None)?)))
        .collect::<Result<Vec<_>>>()?;
    let app = App {
        clients,
        global: engine::Global::new(cli.total_conns, cli.limit),
        dir: cli.out.clone().unwrap_or_else(default_dir),
        mp: MultiProgress::new(),
        tools: media::Tools::find(),
        opts: engine::Options {
            max_conns: cli.max_conns.max(1),
            start_conns: cli.start_conns.max(1),
            adaptive: !cli.fixed,
            user_agent: USER_AGENTS[1].to_string(),
            multi_ip: !cli.single_ip,
            credentials: match &cli.cookies {
                Some(p) => anydl::auth::Credentials::from_netscape(
                    &std::fs::read_to_string(p).map_err(|e| anyhow::anyhow!("can't read {}: {e}", p.display()))?,
                ),
                None => Default::default(),
            },
            ..Default::default()
        },
        mo: media::MediaOpts {
            output_name: None,
            quality: cli.quality.filter(|&q| q != u32::MAX),
            audio: cli.audio.clone(),
            cookies_from_browser: cli.cookies_from_browser.clone(),
            cookies: cli.cookies.clone(),
            items: cli.items.clone(),
            no_playlist: cli.no_playlist,
            info_only: cli.info,
            ..Default::default()
        },
        cli: &cli,
        torrents: tokio::sync::OnceCell::new(),
    };
    let n = links.len();

    let results: Vec<Result<()>> = futures_util::stream::iter(links.iter().enumerate())
        .map(|(i, link)| {
            let app = &app;
            async move {
                let pb = app.mp.add(ProgressBar::new_spinner());
                engine::say(&pb, format!("[{}/{}] {}", i + 1, n, link));
                let r = handle(app, link, &pb).await;
                if let Err(e) = &r {
                    engine::say(&pb, format!("  error ({link}): {e:#}"));
                    pb.abandon();
                }
                r
            }
        })
        .buffer_unordered(cli.jobs.max(1))
        .collect()
        .await;

    let failures = results.iter().filter(|r| r.is_err()).count();
    if failures > 0 {
        anyhow::bail!("{failures} of {n} downloads failed");
    }
    Ok(())
}

struct App<'a> {
    clients: Vec<(String, reqwest::Client)>,
    global: engine::Global,
    dir: PathBuf,
    mp: MultiProgress,
    tools: Option<media::Tools>,
    opts: engine::Options,
    mo: media::MediaOpts,
    cli: &'a Cli,
    torrents: tokio::sync::OnceCell<torrent::Torrents>,
}

impl App<'_> {
    async fn torrent(&self, link: &str, pb: &ProgressBar) -> Result<()> {
        let t = self
            .torrents
            .get_or_try_init(|| async {
                let state = std::env::temp_dir().join("anydl-torrent");
                let t = torrent::Torrents::new(&state, &self.dir, self.cli.upnp).await?;
                t.set_limit(self.cli.limit.map(|l| l as u64));
                Ok::<_, anyhow::Error>(t)
            })
            .await?;
        pb.set_message("reading torrent (magnet links ask other peers for the file list)...");
        pb.enable_steady_tick(std::time::Duration::from_millis(120));
        let info = t.inspect(link).await?;
        engine::say(pb, format!("  {}  [{} files, {}]", info.name, info.files.len(), HumanBytes(info.total)));
        let only = match &self.cli.items {
            Some(spec) => Some(pick_items(spec, info.files.len())?),
            None => None,
        };
        if self.cli.info {
            for (i, f) in info.files.iter().enumerate().take(200) {
                engine::say(pb, format!("    {:>3}. {}  ({})", i + 1, f.path, HumanBytes(f.size)));
            }
            pb.finish_and_clear();
            return Ok(());
        }
        let only = only.map(|v| v.into_iter().map(|i| info.files[i].index).collect());
        let live = Arc::new(engine::Live::default());
        // The command line resumes by running again, so it continues existing files.
        let dl = t.download(link, &self.dir, only, false, live.clone());
        tokio::pin!(dl);
        pb.disable_steady_tick();
        pb.set_style(
            indicatif::ProgressStyle::with_template("  {bar:30.cyan/blue} {bytes}/{total_bytes} {binary_bytes_per_sec} {msg}")
                .unwrap(),
        );
        let path = loop {
            tokio::select! {
                r = &mut dl => break r?,
                _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                    use std::sync::atomic::Ordering::SeqCst;
                    pb.set_length(live.total.load(SeqCst).max(1));
                    pb.set_position(live.done.load(SeqCst));
                    pb.set_message(live.stage.lock().unwrap().clone());
                }
            }
        };
        pb.finish_and_clear();
        engine::say(pb, format!("  saved {}", path.display()));
        Ok(())
    }

    async fn media(&self, link: &str, pb: &ProgressBar) -> Result<()> {
        let Some(tools) = &self.tools else {
            anyhow::bail!("this is a web page; video/audio download needs yt-dlp (run: anydl --install-tools)");
        };
        let ctx = media::Ctx {
            tools,
            mo: &self.mo,
            opts: &self.opts,
            global: &self.global,
            dir: &self.dir,
            mp: &self.mp,
            jobs: self.cli.jobs,
        };
        media::handle(&ctx, link, pb).await
    }
}

async fn handle(app: &App<'_>, link: &str, pb: &ProgressBar) -> Result<()> {
    let (cli, dir, global) = (app.cli, &app.dir, &app.global);
    if torrent::is_torrent(link) {
        return app.torrent(link, pb).await;
    }
    // Known video sites: straight to the media extractor.
    if resolve::is_media_site(link) {
        return app.media(link, pb).await;
    }
    // Use the first identity the server accepts, for the whole download.
    let mut found = None;
    let mut last_err = None;
    let none = Default::default();
    for (ua, c) in &app.clients {
        match resolve::resolve_auth(c, link, &none, &app.opts.credentials, ua).await {
            Ok(kind) => {
                found = Some((ua, c, kind));
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let Some((ua, client, kind)) = found else {
        return Err(last_err.unwrap());
    };
    let _ = (dir, global);
    match kind {
        Kind::Direct(info) => direct(app, ua, client, &info, cli.name.as_deref(), pb).await?,
        Kind::Stream(_) => return app.media(link, pb).await,
        // A web page: video/audio (yt-dlp), then images (gallery-dl), then
        // whatever files the page itself links to.
        Kind::Page(_) => {
            return match app.media(link, pb).await {
                Err(e) if media::is_no_media(&e) || app.tools.is_none() => page_files(app, link, pb).await,
                r => r,
            }
        }
        Kind::Torrent(_) | Kind::Magnet => engine::say(pb, "  torrent: arrives in the torrent phase".into()),
    }
    pb.finish_and_clear();
    Ok(())
}

/// A plain file: our segmented engine.
async fn direct(
    app: &App<'_>,
    ua: &str,
    client: &reqwest::Client,
    info: &probe::ProbeInfo,
    name: Option<&str>,
    pb: &ProgressBar,
) -> Result<()> {
    engine::say(
        pb,
        format!(
            "  file: {}  size: {}  ranges: {}",
            info.filename,
            info.total.map(|t| HumanBytes(t).to_string()).unwrap_or_else(|| "unknown".into()),
            if info.ranges && info.validator().is_some() { "yes (multi-connection)" } else { "single stream" }
        ),
    );
    if app.cli.info {
        if let (true, Some(total)) = (info.ranges, info.total) {
            let f = anydl::mirrors::find(client, &info.origin, &info.final_url, total).await;
            engine::say(pb, format!("  mirrors with the same file: {}", f.urls.len()));
            for u in &f.urls {
                engine::say(pb, format!("    {u}"));
            }
            if let Some(h) = &f.sha256 {
                engine::say(pb, format!("  published SHA-256: {h} (checked after download)"));
            }
        }
        return Ok(());
    }
    let opts = engine::Options { user_agent: ua.to_string(), ..app.opts.clone() };
    let out = engine::download(client, info, &app.dir, name, &opts, &app.global, pb).await?;
    let secs = out.elapsed.as_secs_f64();
    engine::say(
        pb,
        format!(
            "  saved {}  (downloaded {} in {:.1}s, avg {}/s, up to {} connections, {} server{}{}{})",
            out.path.display(),
            HumanBytes(out.bytes),
            secs,
            HumanBytes((out.bytes as f64 / secs) as u64),
            out.peak_conns,
            out.ips,
            if out.ips == 1 { "" } else { "s" },
            if out.mirrors > 0 { format!(" incl. {} mirrors", out.mirrors) } else { String::new() },
            if out.verified == Some(true) { ", SHA-256 verified" } else { "" }
        ),
    );
    Ok(())
}

/// No extractor knows this page: find the files it links to ourselves.
/// Up to 3 files are fetched straight away; with more (a download page with
/// many versions, say) we list them so you can pick, unless --all.
async fn page_files(app: &App<'_>, link: &str, pb: &ProgressBar) -> Result<()> {
    pb.set_message("scanning the page for files...");
    let (ua, client) = &app.clients[1]; // browser identity: pages often refuse others
    let found = scan::scan(client, link).await?;
    if found.is_empty() {
        anyhow::bail!("no video, audio, images or downloadable files found on this page");
    }
    let n = found.len();
    if n > 3 && !app.cli.all {
        engine::say(pb, format!("  found {n} files on this page. Pick one and paste its link, or rerun with --all:"));
        for (i, f) in found.iter().enumerate().take(40) {
            engine::say(pb, format!("    {:>2}. [{:?}] {}", i + 1, f.class, f.url));
        }
        if n > 40 {
            engine::say(pb, format!("    ... and {} more", n - 40));
        }
        pb.finish_and_clear();
        return Ok(());
    }
    engine::say(pb, format!("  found {n} file(s) on the page"));
    let mut failed = 0;
    for f in &found {
        let r = async {
            let info = probe::probe_auth(client, &f.url, &Default::default(), &app.opts.credentials, ua).await?;
            if info.content_type.as_deref().is_some_and(|t| t.contains("text/html")) {
                anyhow::bail!("{} is another web page, not a file", f.url);
            }
            direct(app, ua, client, &info, None, pb).await
        }
        .await;
        if let Err(e) = r {
            engine::say(pb, format!("  skipped {}: {e:#}", f.url));
            failed += 1;
        }
    }
    pb.finish_and_clear();
    if failed == n {
        anyhow::bail!("none of the files on this page could be downloaded");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_rate;

    #[test]
    fn parses_rates() {
        assert_eq!(parse_rate("500K").unwrap(), 512_000);
        assert_eq!(parse_rate("2M").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_rate("1.5mb/s").unwrap(), 1_572_864);
        assert_eq!(parse_rate("1000").unwrap(), 1000);
        assert!(parse_rate("fast").is_err());
    }
}

/// "1,3-5" (1-based, as people count) -> zero-based indexes below `n`.
fn pick_items(spec: &str, n: usize) -> Result<Vec<usize>> {
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<usize>()?, if b.trim().is_empty() { n } else { b.trim().parse::<usize>()? }),
            None => {
                let v = part.parse::<usize>()?;
                (v, v)
            }
        };
        for i in a.max(1)..=b.min(n) {
            if !out.contains(&(i - 1)) {
                out.push(i - 1);
            }
        }
    }
    if out.is_empty() {
        anyhow::bail!("--items picked nothing (the torrent has {n} files)");
    }
    Ok(out)
}
