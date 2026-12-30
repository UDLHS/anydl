//! The download list, driven with the same JSON messages the app sends.
#[path = "../../../engine/tests/common/mod.rs"]
mod common;

use anydl_mobile::Core;
use common::{pattern, ranged, serve, sha256, Resp, Server};
use serde_json::{json, Value};
use std::{
    path::Path,
    time::{Duration, Instant},
};

struct Phone {
    dir: tempfile::TempDir,
}

impl Phone {
    fn new() -> Phone {
        Phone { dir: tempfile::tempdir().unwrap() }
    }
    /// Start the app (again).
    fn open(&self) -> Core {
        let d = self.dir.path();
        let core = Core::open(&d.join("files"), &d.join("out"), &d.join("work")).unwrap();
        ask(&core, json!({"do": "network", "wifi": true}));
        core
    }
    fn out(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join("out").join(name)
    }
}

fn ask(core: &Core, m: Value) -> Value {
    let v: Value = serde_json::from_str(&core.call(&m.to_string())).unwrap();
    assert!(v.get("error").is_none(), "{m} -> {v}");
    v["ok"].clone()
}

fn first(core: &Core) -> Value {
    ask(core, json!({"do": "list"}))[0].clone()
}

fn wait(core: &Core, what: &str, until: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let job = first(core);
        if until(&job) {
            return job;
        }
        assert!(Instant::now() < end, "waiting for {what}: {job}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state(core: &Core, want: &str) -> Value {
    wait(core, want, |j| j["state"] == want)
}

/// Serves the same file fast or, for `/slow…`, slowly enough to be paused.
fn files(size: usize) -> Server {
    let data = pattern(1, size);
    serve(move |r| match r.path() {
        "/page" => Resp { body: b"<html><p>hi</p></html>".to_vec(), ..Resp::new(200).header("Content-Type", "text/html") },
        p if p.starts_with("/slow") => ranged(r, &data, "\"v1\"").paced(32 << 10, Duration::from_millis(25)),
        _ => ranged(r, &data, "\"v1\""),
    })
}

fn hash(p: &Path) -> String {
    sha256(&std::fs::read(p).unwrap())
}

#[test]
fn a_link_is_inspected_and_downloaded() {
    let (web, phone) = (files(3 << 20), Phone::new());
    let core = phone.open();
    let found = ask(&core, json!({"do": "inspect", "text": format!("look at this {} !", web.url("/a.zip"))}));
    assert_eq!((found["kind"].as_str(), found["name"].as_str()), (Some("file"), Some("a.zip")));
    assert_eq!((found["size"].as_u64(), found["resumable"].as_bool()), (Some(3 << 20), Some(true)));

    ask(&core, json!({"do": "add", "kind": "file", "source": found["source"], "name": found["name"], "size": found["size"]}));
    let job = state(&core, "done");
    assert_eq!(job["done"], job["size"]);
    assert_eq!(hash(&phone.out("a.zip")), sha256(&pattern(1, 3 << 20)));
}

/// A site that shows its files only to one session.
#[test]
fn a_sign_in_is_used_for_its_own_site_only() {
    let data = pattern(3, 2 << 20);
    let club = serve(move |r| match r.header("cookie") {
        Some(c) if c.contains("session=abc") => ranged(r, &data, "\"v1\""),
        _ => Resp { body: b"<html>Log in</html>".to_vec(), ..Resp::new(200).header("Content-Type", "text/html") },
    });
    let (other, phone) = (files(1 << 20), Phone::new());
    let core = phone.open();
    let link = club.url("/lecture.pdf");
    assert_eq!(ask(&core, json!({"do": "inspect", "text": link}))["kind"], "page");

    ask(&core, json!({"do": "cookies", "text": "127.0.0.1\tFALSE\t/lecture.pdf\tFALSE\t0\tsession\tabc\n"}));
    let found = ask(&core, json!({"do": "inspect", "text": link}));
    assert_eq!((found["kind"].as_str(), found["size"].as_u64()), (Some("file"), Some(2 << 20)));
    ask(&core, json!({"do": "add", "kind": "file", "source": link, "name": "lecture.pdf"}));
    state(&core, "done");
    assert_eq!(hash(&phone.out("lecture.pdf")), sha256(&pattern(3, 2 << 20)));

    ask(&core, json!({"do": "add", "kind": "file", "source": other.url("/b.bin"), "name": "b.bin"}));
    state(&core, "done");
    assert!(other.requests().iter().all(|r| r.header("cookie").is_none()), "a cookie went to another site");
    let saved = std::fs::read_to_string(phone.dir.path().join("files/jobs.json")).unwrap();
    assert!(!saved.contains("abc"), "a sign-in was written to the list");

    // Signed out.
    ask(&core, json!({"do": "cookies", "text": ""}));
    assert_eq!(ask(&core, json!({"do": "inspect", "text": link}))["kind"], "page");
}

#[test]
fn speed_and_downloads_at_once_can_change_while_running() {
    let (web, phone) = (files(12 << 20), Phone::new());
    let core = phone.open();
    ask(&core, json!({"do": "speed_limit", "bytes": 1 << 20}));
    ask(&core, json!({"do": "at_once", "count": 1}));
    for n in ["a.bin", "b.bin"] {
        ask(&core, json!({"do": "add", "kind": "file", "source": web.url(&format!("/{n}")), "name": n}));
    }
    std::thread::sleep(Duration::from_secs(3));
    let list = ask(&core, json!({"do": "list"}));
    let done: Vec<u64> = list.as_array().unwrap().iter().map(|j| j["done"].as_u64().unwrap()).collect();
    assert!(done.iter().sum::<u64>() < 6 << 20, "faster than allowed: {done:?}");
    assert_eq!(done.iter().filter(|d| **d > 0).count(), 1, "one at a time: {list}");

    ask(&core, json!({"do": "at_once", "count": 2}));
    wait(&core, "both running", |_| {
        ask(&core, json!({"do": "list"})).as_array().unwrap().iter().all(|j| j["done"].as_u64() > Some(0))
    });
    ask(&core, json!({"do": "speed_limit", "bytes": 0}));
    let start = Instant::now();
    wait(&core, "all done", |_| ask(&core, json!({"do": "list"})).as_array().unwrap().iter().all(|j| j["state"] == "done"));
    assert!(start.elapsed() < Duration::from_secs(8), "the limit stayed");
}

/// A video of a playlist: the app looks it up when its turn comes.
#[test]
fn a_video_is_found_later() {
    let (web, phone) = (files(1 << 20), Phone::new());
    let core = phone.open();
    let add = |n: u32| ask(&core, json!({"do": "add", "kind": "media", "later": true, "source": format!("https://site/{n}"), "name": "One.mp4", "info": {"lines": 720}}));
    let id = add(1);
    let job = first(&core);
    assert_eq!((job["state"].as_str(), job["source"].as_str(), job["info"]["lines"].as_u64()), (Some("finding"), Some("https://site/1"), Some(720)));

    // Paused and resumed, held for Wi-Fi, and after a restart: still to be found.
    ask(&core, json!({"do": "pause", "id": id}));
    assert_eq!(first(&core)["state"], "paused");
    ask(&core, json!({"do": "resume", "id": id}));
    ask(&core, json!({"do": "network", "wifi": false, "only_wifi": true}));
    assert_eq!(first(&core)["state"], "waiting");
    drop(core);
    let core = phone.open();
    assert_eq!(first(&core)["state"], "finding");

    let found = json!({"do": "found", "id": id, "name": "One.exe", "size": 5, "info": {"from": "Site"},
        "parts": [{"url": web.url("/v"), "ext": "exe", "size": 5}]});
    ask(&core, found.clone());
    let job = state(&core, "done");
    assert_eq!((job["name"].as_str(), job["info"]["from"].as_str()), (Some("One.exe.mp4"), Some("Site")));
    assert_eq!(hash(&phone.out("One.exe.mp4")), sha256(&pattern(1, 1 << 20)));
    // A late second answer changes nothing.
    ask(&core, found);
    assert_eq!(first(&core)["state"], "done");

    // One that can't be found can be tried again; one paused meanwhile stays so.
    let id = ask(&core, json!({"do": "add", "kind": "media", "later": true, "source": "https://site/2", "name": "Two.mp4"}));
    ask(&core, json!({"do": "failed", "id": id, "error": "gone"}));
    ask(&core, json!({"do": "resume", "id": id}));
    assert_eq!(first(&core)["state"], "finding");
    ask(&core, json!({"do": "pause", "id": id}));
    ask(&core, json!({"do": "found", "id": id, "name": "Two.mp4", "parts": [{"url": web.url("/w"), "ext": "mp4"}]}));
    assert_eq!(first(&core)["state"], "paused");
    ask(&core, json!({"do": "resume", "id": id}));
    state(&core, "done");
}

/// The links of a video stop working in the middle: the app finds new ones.
#[test]
fn links_that_stop_working_are_looked_up_again() {
    let phone = Phone::new();
    let (good, web) = (pattern(1, 1 << 20), std::sync::Arc::new(std::sync::Mutex::new("old".to_string())));
    let works = web.clone();
    let web = serve(move |r| match r.query() == *works.lock().unwrap() || r.path() == "/video" {
        true => ranged(r, &good, "\"v1\""),
        false => Resp::new(403),
    });
    let part = |p: &str, ext: &str| json!({"url": web.url(p), "ext": ext, "size": 1 << 20});
    let core = phone.open();
    let id = ask(&core, json!({"do": "add", "kind": "media", "again": true, "source": "https://site/v", "name": "clip.mp4",
        "info": {"lines": 720}, "parts": [part("/video", "mp4"), part("/sound?gone", "m4a")]}));
    let job = state(&core, "finding");
    assert_eq!((job["source"].as_str(), job["info"]["lines"].as_u64()), (Some("https://site/v"), Some(720)));
    ask(&core, json!({"do": "found", "id": id, "name": "other.mp4", "info": {"lines": 720}, "parts": [part("/new?gone", "mp4"), part("/sound?old", "m4a")]}));
    let job = state(&core, "merging");
    assert_eq!(job["name"], "clip.mp4");
    for p in job["parts"].as_array().unwrap() {
        assert_eq!(hash(Path::new(p.as_str().unwrap())), sha256(&pattern(1, 1 << 20)));
    }
    assert!(web.requests().iter().all(|r| r.path() != "/new"), "the finished part was fetched again");
    ask(&core, json!({"do": "remove", "id": id, "files": true}));

    // Not for ever: then the user is told, and can ask for it.
    let id = ask(&core, json!({"do": "add", "kind": "media", "again": true, "source": "https://site/w", "name": "w.m4a", "parts": [part("/w?gone", "m4a")]}));
    for _ in 0..3 {
        state(&core, "finding");
        ask(&core, json!({"do": "found", "id": id, "name": "w.m4a", "parts": [part("/w?gone", "m4a")]}));
    }
    state(&core, "failed");
    ask(&core, json!({"do": "resume", "id": id}));
    assert_eq!(first(&core)["state"], "finding");
    ask(&core, json!({"do": "found", "id": id, "name": "w.m4a", "parts": [part("/w?old", "m4a")]}));
    state(&core, "done");
}

#[test]
fn removing_from_the_list_keeps_the_file() {
    let (web, phone) = (files(1 << 20), Phone::new());
    let core = phone.open();
    let id = ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/a.bin"), "name": "a.bin"}));
    state(&core, "done");
    ask(&core, json!({"do": "remove", "id": id, "files": false}));
    assert_eq!(ask(&core, json!({"do": "list"})), json!([]));
    assert!(phone.out("a.bin").exists());
}

#[test]
fn pages_and_video_sites_go_to_yt_dlp() {
    let (web, phone) = (files(1 << 10), Phone::new());
    let core = phone.open();
    for link in [web.url("/page"), "https://www.tiktok.com/@a/video/1".into(), "https://youtu.be/abc".into()] {
        assert_eq!(ask(&core, json!({"do": "inspect", "text": link}))["kind"], "page");
    }
    let v: Value = serde_json::from_str(&core.call(r#"{"do":"inspect","text":"no link here"}"#)).unwrap();
    assert!(v["error"].as_str().unwrap().contains("no link"));
}

#[test]
fn pause_resume_and_restart_continue_the_same_file() {
    // Each connection keeps up to 1 MB in memory, so small files prove nothing.
    let size = 40 << 20;
    let (web, phone) = (files(size), Phone::new());
    let core = phone.open();
    let id = ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/slow.bin"), "name": "slow.bin"}));
    wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 8 << 20);
    ask(&core, json!({"do": "pause", "id": id}));
    // Resuming at once, while the old task is still stopping.
    ask(&core, json!({"do": "resume", "id": id}));
    wait(&core, "more data", |j| j["state"] == "active" && j["done"].as_u64().unwrap() > 20 << 20);

    // The app is closed mid-download: it must go on by itself.
    drop(core);
    let before = web.requests().len();
    let core = phone.open();
    let job = state(&core, "done");
    assert_eq!(job["size"].as_u64(), Some(size as u64));
    assert_eq!(hash(&phone.out("slow.bin")), sha256(&pattern(1, size)));
    let asked: u64 = web.requests()[before..].iter().filter_map(|r| r.range()).filter(|(a, b)| b > a).map(|(a, b)| b - a + 1).sum();
    // More than 20 MB had arrived, less what was still in memory.
    assert!(asked < 32 << 20, "too much was fetched again: {asked}");
    let names: Vec<_> = std::fs::read_dir(phone.dir.path().join("out")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["slow.bin"], "leftovers");
}

#[test]
fn removing_a_running_download_deletes_its_parts_only() {
    let (web, phone) = (files(6 << 20), Phone::new());
    let core = phone.open();
    std::fs::create_dir_all(phone.out("")).unwrap();
    std::fs::write(phone.out("mine.txt"), "keep").unwrap();
    let id = ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/slow.bin"), "name": "slow.bin"}));
    wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 1 << 20);
    ask(&core, json!({"do": "remove", "id": id}));
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let names: Vec<_> = std::fs::read_dir(phone.out("")).unwrap().map(|e| e.unwrap().file_name()).collect();
        if names == ["mine.txt"] {
            break;
        }
        assert!(Instant::now() < end, "left: {names:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(ask(&core, json!({"do": "list"})), json!([]));
}

#[test]
fn a_video_in_two_parts_waits_for_the_app_to_join_it() {
    let (web, phone) = (files(1 << 20), Phone::new());
    let core = phone.open();
    let part = |p: &str, ext: &str| {
        json!({"url": web.url(p), "ext": ext, "headers": {"Referer": "https://example.org/", "User-Agent": "test"}, "size": 1 << 20})
    };
    ask(&core, json!({"do": "add", "kind": "media", "source": "https://example.org/v", "name": "clip.mp4",
        "parts": [part("/v", "mp4"), part("/a", "m4a")]}));
    let job = state(&core, "merging");
    let parts: Vec<&str> = job["parts"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
    assert_eq!(parts.len(), 2);
    for p in &parts {
        assert_eq!(hash(Path::new(p)), sha256(&pattern(1, 1 << 20)));
    }
    assert!(web.requests().iter().all(|r| r.header("user-agent") == Some("test")));

    // Closing the app now must not lose the parts.
    drop(core);
    let core = phone.open();
    assert_eq!(first(&core)["parts"], job["parts"]);
    std::fs::write(phone.out("clip.mp4"), "joined").unwrap();
    ask(&core, json!({"do": "merged", "id": job["id"], "path": phone.out("clip.mp4")}));
    assert_eq!(first(&core)["state"], "done");
    assert!(!Path::new(parts[0]).exists(), "parts were left behind");
}

/// A video in 12 pieces, encrypted, and served from links that change with
/// every playlist. `/slow…` can be paused; the third piece fails once.
#[test]
fn a_video_in_pieces_is_put_together_and_continues() {
    use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
    let plain: Vec<Vec<u8>> = (0..12).map(|i| pattern(i, 300_000 + i as usize * 7)).collect();
    let whole: Vec<u8> = plain.concat();
    let (key, asked, failed) = ([7u8; 16], std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicBool::new(false));
    let web = serve(move |r| {
        assert_eq!(r.header("referer"), Some("http://example.org/"));
        let path = r.path().to_string();
        if path.ends_with(".m3u8") {
            let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let slow = if path.starts_with("/slow") { "slow" } else { "fast" };
            let list: String = (0..12).map(|i| format!("#EXTINF:4,\n{slow}{i}.ts?token={n}\n")).collect();
            let list = format!("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"/key\"\n{list}#EXT-X-ENDLIST\n");
            return Resp { body: list.into_bytes(), ..Resp::new(200) };
        }
        if path == "/key" {
            return Resp { body: key.to_vec(), ..Resp::new(200) };
        }
        let i: usize = path[5..].trim_end_matches(".ts").parse().unwrap();
        if i == 2 && !failed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Resp::new(503);
        }
        let iv = (i as u128).to_be_bytes();
        let body = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &iv.into()).encrypt_padded_vec_mut::<Pkcs7>(&plain[i]);
        let answer = Resp { body, ..Resp::new(200) };
        if path.starts_with("/slow") { answer.paced(16 << 10, Duration::from_millis(60)) } else { answer }
    });
    let phone = Phone::new();
    let core = phone.open();
    let add = |link: String| {
        ask(&core, json!({"do": "add", "kind": "media", "source": "https://example.org/v", "name": "clip.mp4", "size": 9_000_000,
            "parts": [{"url": link, "ext": "ts", "headers": {"Referer": "http://example.org/"}, "size": 9_000_000, "pieces": "playlist"}]}))
    };
    let file = |job: &Value| {
        assert_eq!(job["parts"].as_array().unwrap().len(), 1);
        std::path::PathBuf::from(job["parts"][0].as_str().unwrap())
    };
    add(web.url("/fast.m3u8"));
    let job = state(&core, "merging");
    assert_eq!(hash(&file(&job)), sha256(&whole));
    assert_eq!(job["size"].as_u64(), Some(whole.len() as u64), "the guess stayed");
    assert!(!phone.out("clip.mp4").exists());

    let before = web.requests().len();
    let id = add(web.url("/slow.m3u8"));
    wait(&core, "some pieces", |j| j["done"].as_u64() > Some(1_500_000));
    ask(&core, json!({"do": "pause", "id": id}));
    let job = state(&core, "paused");
    assert!(job["done"].as_u64() < job["size"].as_u64());
    // Whatever was still on its way gets logged first.
    std::thread::sleep(Duration::from_millis(300));
    let first_run: Vec<String> = web.requests()[before..].iter().map(|r| r.path().to_string()).collect();
    ask(&core, json!({"do": "resume", "id": id}));
    let job = state(&core, "merging");
    assert_eq!(hash(&file(&job)), sha256(&whole));
    let second: Vec<String> = web.requests()[before + first_run.len()..].iter().map(|r| r.path().to_string()).collect();
    assert!(!second.contains(&"/slow0.ts".to_string()), "started over: {second:?}");
    let old: Vec<_> = web.requests()[before + first_run.len()..].iter().filter(|r| r.path().ends_with(".ts") && r.query() != "token=2").cloned().collect();
    assert!(old.is_empty(), "old links were used: {old:?}");

    // Removing takes the pieces along.
    let folder = file(&job).parent().unwrap().to_path_buf();
    ask(&core, json!({"do": "remove", "id": id}));
    assert!(!folder.exists());
}

/// Separate picture and sound, each as a list of links (DASH).
#[test]
fn listed_pieces_and_a_dead_one() {
    let web = serve(|r| match r.path() {
        "/v/gone" => Resp::new(404),
        p => Resp { body: p.repeat(1000).into_bytes(), ..Resp::new(200) },
    });
    let phone = Phone::new();
    let core = phone.open();
    let part = |list: &[&str]| json!({"url": web.url("/v/"), "ext": "mp4", "size": 5000, "pieces": {"list": list}});
    let add = |parts: Vec<Value>| ask(&core, json!({"do": "add", "kind": "media", "source": "https://example.org/v", "name": "c.mp4", "parts": parts}));
    add(vec![part(&["init", "1", "/x/2"]), part(&["a"])]);
    let job = state(&core, "merging");
    let read = |i: usize| std::fs::read_to_string(job["parts"][i].as_str().unwrap()).unwrap();
    assert_eq!(read(0), ["/v/init", "/v/1", "/x/2"].map(|p| p.repeat(1000)).concat());
    assert_eq!(read(1), "/v/a".repeat(1000));

    add(vec![part(&["init", "gone"])]);
    assert!(state(&core, "failed")["error"].as_str().unwrap().contains("no longer works"));
}

#[test]
fn pictures_go_into_their_own_folder() {
    let (web, phone) = (files(200 << 10), Phone::new());
    let core = phone.open();
    std::fs::create_dir_all(phone.out("Trip")).unwrap();
    let parts = |n: usize| (0..n).map(|i| json!({"url": web.url(&format!("/{i}")), "ext": "jpeg"})).collect::<Vec<_>>();
    ask(&core, json!({"do": "add", "kind": "photos", "source": "https://example.org/p", "name": "Trip", "parts": parts(3)}));
    let job = state(&core, "done");
    assert_eq!(job["size"].as_u64(), Some(600 << 10));
    let mut names: Vec<_> = std::fs::read_dir(phone.out("Trip (1)")).unwrap().map(|e| e.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["01.jpeg", "02.jpeg", "03.jpeg"]);
    assert_eq!(std::fs::read_dir(phone.out("Trip")).unwrap().count(), 0, "wrote into someone else's folder");

    ask(&core, json!({"do": "add", "kind": "photos", "source": "https://example.org/p", "name": "One", "parts": parts(1)}));
    state(&core, "done");
    assert_eq!(hash(&phone.out("One.jpeg")), sha256(&pattern(1, 200 << 10)));
}

/// A site may call its "video" an app, which would open the installer.
#[test]
fn a_video_or_picture_never_becomes_an_app() {
    let (web, phone) = (files(200 << 10), Phone::new());
    let core = phone.open();
    for (kind, name) in [("media", "Funny cats.apk"), ("media", "mp3"), ("photos", "Cat")] {
        let part = json!({"url": web.url("/1"), "ext": "apk"});
        ask(&core, json!({"do": "add", "kind": kind, "source": "https://example.org/v", "name": name, "parts": [part]}));
        state(&core, "done");
    }
    for name in ["Funny cats.apk.mp4", "mp3.mp4", "Cat.jpg"] {
        assert!(phone.out(name).is_file(), "{name}");
    }
}

#[test]
fn a_download_waits_for_wifi_and_can_be_told_not_to() {
    let (web, phone) = (files(40 << 20), Phone::new());
    let core = phone.open();
    ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/slow.bin"), "name": "a.bin", "wifi": true, "info": {"site": "x"}}));
    let job = wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 8 << 20);
    assert_eq!(job["info"]["site"], "x");
    let strip: Vec<u64> = serde_json::from_value(job["strip"].clone()).unwrap();
    assert!(strip.len() == 8 && strip.iter().any(|&p| p > 0) && strip.iter().any(|&p| p < 100), "{strip:?}");

    // Wi-Fi is gone: it stops, and says so.
    ask(&core, json!({"do": "network", "wifi": false}));
    let id = state(&core, "waiting")["id"].clone();
    std::thread::sleep(Duration::from_secs(1));
    let held = first(&core)["done"].as_u64().unwrap();
    assert!(first(&core)["strip"].as_array().unwrap().iter().any(|p| p.as_u64() > Some(0)), "the strip is kept");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(first(&core)["done"].as_u64().unwrap(), held, "still downloading");

    // Back on Wi-Fi it continues; off again, the user can insist.
    ask(&core, json!({"do": "network", "wifi": true}));
    wait(&core, "more data", |j| j["state"] == "active" && j["done"].as_u64().unwrap() > held);
    ask(&core, json!({"do": "network", "wifi": false}));
    state(&core, "waiting");
    ask(&core, json!({"do": "resume", "id": id}));
    state(&core, "done");
    assert_eq!(hash(&phone.out("a.bin")), sha256(&pattern(1, 40 << 20)));
}

#[test]
fn only_on_wifi_holds_everything_else() {
    let (web, phone) = (files(1 << 20), Phone::new());
    let core = phone.open();
    ask(&core, json!({"do": "network", "wifi": false, "only_wifi": true}));
    let add = |wifi: Value| ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/a"), "name": "a.bin", "wifi": wifi}));
    add(json!(false));
    state(&core, "done");
    add(Value::Null);
    state(&core, "waiting");
    ask(&core, json!({"do": "network", "wifi": false}));
    assert!(state(&core, "done")["finished"].as_u64().unwrap() > 0);
}

#[test]
fn deleting_takes_only_what_was_saved() {
    let (web, phone) = (files(100 << 10), Phone::new());
    let core = phone.open();
    let parts: Vec<_> = (0..2).map(|i| json!({"url": web.url(&format!("/{i}")), "ext": "jpeg"})).collect();
    ask(&core, json!({"do": "add", "kind": "photos", "source": "https://example.org/p", "name": "Trip", "parts": parts}));
    let id = state(&core, "done")["id"].clone();
    std::fs::write(phone.out("Trip/mine.txt"), "keep").unwrap();
    ask(&core, json!({"do": "remove", "id": id, "files": true}));
    assert!(phone.out("Trip/mine.txt").exists() && !phone.out("Trip/01.jpeg").exists());

    for files in [false, true] {
        ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/a"), "name": "a.bin"}));
        let id = state(&core, "done")["id"].clone();
        ask(&core, json!({"do": "remove", "id": id, "files": files}));
        assert_eq!(phone.out("a.bin").exists(), !files);
        let _ = std::fs::remove_file(phone.out("a.bin"));
    }
}

#[test]
fn long_sinhala_titles_fit_and_keep_their_ending() {
    let (web, phone) = (files(1000), Phone::new());
    let core = phone.open();
    let name = format!("{}.mp4", "ශ්‍රී ලංකා ".repeat(20));
    ask(&core, json!({"do": "add", "kind": "media", "source": "https://example.org/v", "name": name, "parts": [{"url": web.url("/a"), "ext": "mp4"}]}));
    let saved = state(&core, "done")["name"].as_str().unwrap().to_string();
    assert!(saved.starts_with("ශ්‍රී ලංකා") && saved.ends_with(".mp4") && saved.len() <= 230, "{saved}");
}

#[test]
fn removing_half_a_post_leaves_nothing_behind() {
    let (web, phone) = (files(3 << 20), Phone::new());
    let core = phone.open();
    let parts = json!([{"url": web.url("/a"), "ext": "jpeg"}, {"url": web.url("/slow"), "ext": "jpeg"}]);
    let id = ask(&core, json!({"do": "add", "kind": "photos", "source": "https://example.org/p", "name": "Trip", "parts": parts}));
    wait(&core, "the second picture", |j| j["done"].as_u64().unwrap() > 3 << 20);
    ask(&core, json!({"do": "remove", "id": id}));
    let end = Instant::now() + Duration::from_secs(15);
    while phone.out("Trip").exists() {
        assert!(Instant::now() < end, "left: {:?}", std::fs::read_dir(phone.out("Trip")).unwrap().collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_dead_link_fails_with_a_reason_and_can_be_retried() {
    let phone = Phone::new();
    let web = serve(|_| Resp::new(404));
    let core = phone.open();
    let id = ask(&core, json!({"do": "add", "kind": "file", "source": web.url("/x.zip"), "name": "x.zip"}));
    let job = state(&core, "failed");
    assert!(job["error"].as_str().unwrap().contains("404"), "{job}");
    ask(&core, json!({"do": "resume", "id": id}));
    state(&core, "failed");
    assert_eq!(std::fs::read_dir(phone.out("")).unwrap().count(), 0);
}

#[test]
fn a_damaged_list_is_kept_aside() {
    let phone = Phone::new();
    let files = phone.dir.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("jobs.json"), "[{").unwrap();
    let core = phone.open();
    assert_eq!(ask(&core, json!({"do": "list"})), json!([]));
    assert_eq!(std::fs::read(files.join("jobs.damaged.json")).unwrap(), b"[{");
}

/// A seeder and its tracker, all on this PC: no internet needed.
struct Seeder {
    _runtime: tokio::runtime::Runtime,
    tracker: Server,
}

impl Seeder {
    /// Shares `folder`, slowly enough to be paused.
    fn new(folder: &Path) -> Seeder {
        Seeder::with(folder, 6)
    }

    fn with(folder: &Path, megabytes: u32) -> Seeder {
        use librqbit::{AddTorrent, AddTorrentOptions, limits::LimitsConfig, CreateTorrentOptions, ListenerOptions, Session, SessionOptions};
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let reply = std::sync::Arc::new(std::sync::Mutex::new((vec![], vec![])));
        let answers = reply.clone();
        let tracker = serve(move |r| {
            let (torrent, peers) = answers.lock().unwrap().clone();
            Resp { body: if r.path() == "/pack.torrent" { torrent } else { peers }, ..Resp::new(200) }
        });
        runtime.block_on(async {
            let options = SessionOptions {
                dht: None,
                disable_local_service_discovery: true,
                listen: Some(ListenerOptions { listen_addr: "127.0.0.1:0".parse().unwrap(), ..Default::default() }),
                ratelimits: LimitsConfig { upload_bps: std::num::NonZeroU32::new(megabytes << 20), download_bps: None },
                ..Default::default()
            };
            let session = Session::new_with_opts(folder.into(), options).await.unwrap();
            let made = CreateTorrentOptions { trackers: vec![tracker.url("/announce")], piece_length: Some(256 << 10), ..Default::default() };
            let torrent = librqbit::create_torrent(folder, made, &librqbit::spawn_utils::BlockingSpawner::new(1)).await.unwrap().as_bytes().unwrap();
            let port = session.listen_addr().unwrap().port();
            println!("peer port {port}");
            let mut peers = b"d8:intervali5e5:peers6:\x7f\x00\x00\x01".to_vec();
            peers.extend(port.to_be_bytes());
            peers.push(b'e');
            *reply.lock().unwrap() = (torrent.to_vec(), peers);
            let own = AddTorrentOptions { overwrite: true, output_folder: Some(folder.display().to_string()), ..Default::default() };
            let handle = session.add_torrent(AddTorrent::from_bytes(torrent), Some(own)).await.unwrap().into_handle().unwrap();
            handle.wait_until_completed().await.unwrap();
        });
        Seeder { _runtime: runtime, tracker }
    }
}

/// Shares the folder in `ANYDL_SHARE` with a phone on USB for 20 minutes.
/// Run `adb reverse tcp:PORT tcp:PORT` for both ports it prints, then open the
/// link in the app: `cargo test --test jobs share_with -- --ignored --nocapture`
#[test]
#[ignore = "for testing on a real phone"]
fn share_with_a_phone() {
    let seeder = Seeder::with(Path::new(&std::env::var("ANYDL_SHARE").unwrap()), 24);
    println!("link {}", seeder.tracker.url("/pack.torrent"));
    std::thread::sleep(Duration::from_secs(1200));
}

#[test]
fn a_torrent_downloads_pauses_and_continues_after_a_restart() {
    let source = tempfile::tempdir().unwrap();
    let folder = source.path().join("pack");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    std::fs::write(folder.join("a.bin"), pattern(1, 30 << 20)).unwrap();
    std::fs::write(folder.join("sub/b.bin"), pattern(2, 10 << 20)).unwrap();
    let seeder = Seeder::new(&folder);

    let phone = Phone::new();
    let core = phone.open();
    let found = ask(&core, json!({"do": "inspect", "text": seeder.tracker.url("/pack.torrent")}));
    assert_eq!((found["kind"].as_str(), found["name"].as_str()), (Some("torrent"), Some("pack")));
    assert_eq!((found["files"].as_array().unwrap().len(), found["size"].as_u64()), (2, Some(40 << 20)));

    let id = ask(&core, json!({"do": "add", "kind": "torrent", "source": found["source"], "name": found["name"], "size": found["size"]}));
    wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 8 << 20);
    let strip = first(&core)["strip"].clone();
    assert!(strip.as_array().unwrap().len() == 40 && strip.as_array().unwrap().iter().any(|p| p == 100), "{strip}");
    ask(&core, json!({"do": "pause", "id": id}));
    std::thread::sleep(Duration::from_secs(1));
    drop(core);

    let core = phone.open();
    assert_eq!(first(&core)["state"], "paused");
    ask(&core, json!({"do": "resume", "id": id}));
    let back = wait(&core, "peers", |j| j["stage"].as_str().unwrap().starts_with("Downloading"));
    assert!(back["done"].as_u64().unwrap() > 4 << 20, "started over: {back}");
    state(&core, "done");
    assert_eq!(hash(&phone.out("pack/a.bin")), sha256(&pattern(1, 30 << 20)));
    assert_eq!(hash(&phone.out("pack/sub/b.bin")), sha256(&pattern(2, 10 << 20)));

    // Deleting leaves other people's files alone.
    std::fs::write(phone.out("pack/mine.txt"), "keep").unwrap();
    ask(&core, json!({"do": "remove", "id": id, "files": true}));
    assert!(phone.out("pack/mine.txt").exists() && !phone.out("pack/a.bin").exists() && !phone.out("pack/sub").exists());
    std::fs::remove_dir_all(phone.out("pack")).unwrap();

    // One picked file only.
    let b = found["files"].as_array().unwrap().iter().find(|f| f["name"] == "sub/b.bin").unwrap()["index"].clone();
    ask(&core, json!({"do": "add", "kind": "torrent", "source": found["source"], "name": "pack", "size": 10 << 20, "only": [b]}));
    let done = state(&core, "done");
    assert_eq!(done["size"].as_u64(), Some(10 << 20));
    assert_eq!(hash(&phone.out("pack/sub/b.bin")), sha256(&pattern(2, 10 << 20)));
    assert!(!phone.out("pack/a.bin").exists());

    // Removed halfway: not even the empty files of what wasn't picked stay.
    ask(&core, json!({"do": "remove", "id": done["id"], "files": true}));
    assert!(!phone.out("pack").exists());
    let a = found["files"].as_array().unwrap().iter().find(|f| f["name"] == "a.bin").unwrap()["index"].clone();
    let id = ask(&core, json!({"do": "add", "kind": "torrent", "source": found["source"], "name": "pack", "size": 30 << 20, "only": [a]}));
    wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 1 << 20);
    ask(&core, json!({"do": "pause", "id": id}));
    std::thread::sleep(Duration::from_secs(1));
    ask(&core, json!({"do": "remove", "id": id, "files": true}));
    assert!(!phone.out("pack").exists(), "{:?}", std::fs::read_dir(phone.out("pack")).unwrap().flatten().collect::<Vec<_>>());

    // The same after a pause and a finish.
    let id = ask(&core, json!({"do": "add", "kind": "torrent", "source": found["source"], "name": "pack", "size": 30 << 20, "only": [a]}));
    wait(&core, "some data", |j| j["done"].as_u64().unwrap() > 1 << 20);
    ask(&core, json!({"do": "pause", "id": id}));
    std::thread::sleep(Duration::from_secs(1));
    ask(&core, json!({"do": "resume", "id": id}));
    state(&core, "done");
    assert!(phone.out("pack/a.bin").exists() && !phone.out("pack/sub").exists());
}
