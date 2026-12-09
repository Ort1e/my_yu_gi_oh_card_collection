//! The public copy of the collections (`export-public`): the app's own
//! public pages saved as static files, for a web hosting where nothing runs.
//!
//! [`write_site`] asks the app for its pages, in-process, while
//! [`public_copy`] is true: the templates then leave out what is private
//! (`{% if !common::export::public_copy() %}`: the private menus, the edit
//! buttons and filters, lots and prices paid, notes). It starts from
//! [`Site::start`] and follows the links, only to the addresses
//! [`Site::public`] accepts (never `/lots`, `/sellers`…). Each page is saved
//! under a flat name, its links rewritten to these files (a link to
//! anything else becomes `#`):
//!
//! ```text
//! index.html                the first start page, again
//! cards.html                /cards
//! cards-page-2.html         /cards?page=2 (only `page` and `view` are kept)
//! cards-12.html             /cards/12
//! img/card-image-12.webp    /card-image/12, at most 360 px wide (smaller if the budget asks)
//! static/…                  the stylesheets and scripts the pages use
//! ```

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use axum::body::Body;
use axum::http::{header, Request};
use axum::Router;
use regex::{Captures, Regex};
use tower::ServiceExt;
use url::Url;

use crate::photos;

/// The file that marks a folder as an export: only such a folder (or a
/// missing or empty one) is emptied and written again.
const MARKER: &str = ".public-export";

/// How a picture's copy is made: its largest width (the grids, the card pages,
/// the picture seen large on hover or full screen) and its WebP quality.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub width: u32,
    pub quality: f32,
}

/// The pictures' settings, from the best to the **floor** (the last one:
/// still readable at the tiles' 170-250 px; the export fails rather than go
/// under it). The first one that makes the copy fit its size budget is used.
/// The OVH plan is the reason (100 MB, then 55 MB wanted). Measured
/// 2026-11-14 on 824 pictures (WebP q85): 65 MB at 480 px, 41 MB at 360 px,
/// 34 MB at 320 px.
pub const LADDER: [Step; 7] = [
    Step {
        width: 360,
        quality: photos::WEBP_QUALITY,
    },
    Step {
        width: 360,
        quality: 75.0,
    },
    Step {
        width: 360,
        quality: 65.0,
    },
    Step {
        width: 360,
        quality: 55.0,
    },
    Step {
        width: 320,
        quality: 55.0,
    },
    Step {
        width: 280,
        quality: 50.0,
    },
    Step {
        width: 240,
        quality: 45.0,
    },
];

/// The query parameters a copied page keeps: the others (filters) aren't
/// in the copy.
const KEPT_PARAMETERS: [&str; 2] = ["page", "view"];

tokio::task_local! {
    static PUBLIC_COPY: ();
}

/// Whether the page being rendered goes into the public copy: the
/// templates leave out what is private then.
pub fn public_copy() -> bool {
    PUBLIC_COPY.try_with(|_| ()).is_ok()
}

/// What to copy.
pub struct Site<'a> {
    /// The app, with the login off (it is asked here, not over the network).
    pub app: Router,
    /// The pages to start from; the first one is also `index.html`.
    pub start: &'a [&'a str],
    /// Whether an address (its path) may be in the copy: pages and pictures.
    pub public: fn(&str) -> bool,
    /// Where `/static` is (`static`).
    pub static_dir: &'a Path,
    /// The most the copy may weigh, in bytes: the pictures are made smaller
    /// down the [`LADDER`] until it fits, the export fails below its floor.
    /// `None` = no limit (the first step).
    pub budget: Option<u64>,
}

/// What [`write_site`] wrote.
#[derive(Debug, Default, PartialEq)]
pub struct Written {
    pub pages: usize,
    pub pictures: usize,
    /// Pages or pictures the app couldn't give (their links became `#`).
    pub missing: usize,
    pub bytes: u64,
    /// The setting the pictures were made with.
    pub step: Option<Step>,
}

/// Write the copy into `out` (emptied first; refused if it holds something
/// else than an earlier export).
pub async fn write_site(site: Site<'_>, out: &Path) -> anyhow::Result<Written> {
    prepare(out)?;
    let mut written = Written::default();

    // address → its file in the copy
    let mut files: HashMap<String, String> = HashMap::new();
    let mut pages: Vec<(String, String, String)> = Vec::new();
    let mut statics: BTreeSet<String> = BTreeSet::new();
    let mut missing: HashSet<String> = HashSet::new();
    // the pictures as the app gave them: made after the crawl, to fit the budget
    let mut originals: Vec<(String, String, axum::body::Bytes)> = Vec::new();
    let mut queue: VecDeque<String> = site.start.iter().map(|s| s.to_string()).collect();

    while let Some(address) = queue.pop_front() {
        if files.contains_key(&address) || missing.contains(&address) {
            continue;
        }

        let request = Request::get(&address).body(Body::empty())?;
        let (kind, bytes) = PUBLIC_COPY
            .scope((), async {
                let response = site.app.clone().oneshot(request).await?;
                if !response.status().is_success() {
                    return Ok::<_, anyhow::Error>(None);
                }
                let kind = response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string();
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
                Ok(Some((kind, bytes)))
            })
            .await?
            .unzip();
        let (Some(kind), Some(bytes)) = (kind, bytes) else {
            tracing::warn!(address, "not in the copy: the app doesn't give it");
            missing.insert(address);
            continue;
        };

        if kind.starts_with("image/") {
            let name = format!("img/{}.webp", flat_name(&address));
            files.insert(address.clone(), name.clone());
            originals.push((address, name, bytes));
            continue;
        }

        let html = String::from_utf8(bytes.to_vec())?;
        for link in links(&html) {
            match target(&address, &link) {
                Target::Static(path) => {
                    statics.insert(path);
                }
                Target::App(next) if (site.public)(path_of(&next)) => queue.push_back(next),
                _ => {}
            }
        }
        let name = format!("{}.html", flat_name(&address));
        files.insert(address.clone(), name.clone());
        pages.push((address, name, html));
    }

    // the first step: a picture that can't be read is left out
    let first = LADDER[0];
    let mut made = make_pictures(&originals, first).await?;
    made.retain(|(address, name, copy)| {
        if copy.is_some() {
            return true;
        }
        tracing::warn!(address, name, "unreadable picture");
        files.remove(address);
        missing.insert(address.clone());
        false
    });
    originals.retain(|(address, ..)| files.contains_key(address));
    written.missing = missing.len();

    for path in &statics {
        let relative = path.trim_start_matches("/static/");
        let to = out.join("static").join(relative);
        std::fs::create_dir_all(to.parent().expect("a file in static/"))?;
        if let Err(error) = std::fs::copy(site.static_dir.join(relative), &to) {
            tracing::warn!(path, %error, "static file not copied");
        }
    }

    for (i, (address, name, html)) in pages.iter().enumerate() {
        let html = rewrite(html, address, &files);
        std::fs::write(out.join(name), &html)?;
        if i == 0 {
            std::fs::write(out.join("index.html"), &html)?;
        }
        written.pages += 1;
    }

    // the pictures: the first step that fits what the pages leave of the budget
    let pages_size = folder_size(out)?;
    let mut step = first;
    if let Some(budget) = site.budget {
        let mut total = pictures_size(&made);
        for next in LADDER.iter().skip(1) {
            if pages_size + total <= budget {
                break;
            }
            step = *next;
            made = make_pictures(&originals, step).await?;
            total = pictures_size(&made);
        }
        if pages_size + total > budget {
            anyhow::bail!(
                "the copy weighs {:.1} MB at the lowest picture setting ({} px, quality {}), \
                 over the {:.1} MB budget:\n{}",
                (pages_size + total) as f64 / 1e6,
                step.width,
                step.quality,
                budget as f64 / 1e6,
                breakdown(pages_size, &made)
            );
        }
    }
    std::fs::create_dir_all(out.join("img"))?;
    for (_, name, copy) in &made {
        if let Some(copy) = copy {
            std::fs::write(out.join(name), copy)?;
            written.pictures += 1;
        }
    }
    written.step = Some(step);
    written.bytes = folder_size(out)?;
    Ok(written)
}

/// A picture's address, its file and its copy (`None` = unreadable).
type Made = (String, String, Option<Vec<u8>>);

/// Every picture made at `step`, in parallel.
async fn make_pictures(
    originals: &[(String, String, axum::body::Bytes)],
    step: Step,
) -> anyhow::Result<Vec<Made>> {
    // as many at once as there are processors: a task per picture at once
    // would pile up hundreds of decoded images
    let workers = std::thread::available_parallelism().map_or(2, usize::from);
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(workers));
    let mut tasks = tokio::task::JoinSet::new();
    for (i, (_, _, bytes)) in originals.iter().enumerate() {
        let bytes = bytes.clone();
        let permit = permits.clone().acquire_owned().await?;
        tasks.spawn_blocking(move || {
            let copy = photos::thumbnail(&bytes, step.width, step.quality).ok();
            drop(permit);
            (i, copy)
        });
    }
    let mut copies: Vec<Option<Vec<u8>>> = vec![None; originals.len()];
    while let Some(done) = tasks.join_next().await {
        let (i, copy) = done?;
        copies[i] = copy;
    }
    Ok(originals
        .iter()
        .zip(copies)
        .map(|((address, name, _), copy)| (address.clone(), name.clone(), copy))
        .collect())
}

fn pictures_size(made: &[Made]) -> u64 {
    made.iter()
        .map(|(_, _, copy)| copy.as_ref().map_or(0, |c| c.len() as u64))
        .sum()
}

/// Where the weight is, for the failure message: the pages, then each kind of
/// picture (the first part of its address: `card-image`, `pokemon`, `books`…).
fn breakdown(pages_size: u64, made: &[Made]) -> String {
    let mut kinds: std::collections::BTreeMap<&str, (usize, u64)> = Default::default();
    for (address, _, copy) in made {
        let kind = address
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or("");
        let entry = kinds.entry(kind).or_default();
        entry.0 += 1;
        entry.1 += copy.as_ref().map_or(0, |c| c.len() as u64);
    }
    let mut lines = vec![format!(
        "  pages and files: {:.1} MB",
        pages_size as f64 / 1e6
    )];
    for (kind, (count, size)) in kinds {
        lines.push(format!(
            "  {kind}: {count} pictures, {:.1} MB",
            size as f64 / 1e6
        ));
    }
    lines.join("\n")
}

/// Where a link goes.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// Another site, an anchor, `mailto:`…: kept as it is.
    Outside,
    /// A file of `/static`: `/static/css/style.css`.
    Static(String),
    /// A page or picture of the app: its path and kept query.
    App(String),
}

static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\b(href|src)="([^"]*)""#).expect("a valid regex"));

/// The links of a page (its `href` and `src`, decoded).
fn links(html: &str) -> Vec<String> {
    ATTRIBUTE
        .captures_iter(html)
        .map(|c| decode(&c[2]))
        .collect()
}

/// The page's links pointed at the copy's files, `#` when not in it.
fn rewrite(html: &str, address: &str, files: &HashMap<String, String>) -> String {
    ATTRIBUTE
        .replace_all(html, |c: &Captures| {
            let link = decode(&c[2]);
            let new = match target(address, &link) {
                Target::Outside => return c[0].to_string(),
                Target::Static(path) => path.trim_start_matches('/').to_string(),
                Target::App(next) => files.get(&next).cloned().unwrap_or_else(|| "#".into()),
            };
            format!(r#"{}="{new}""#, &c[1])
        })
        .into_owned()
}

/// Askama escapes `&`, `/`, quotes in attributes: their link as written.
fn decode(attribute: &str) -> String {
    attribute
        .replace("&#x2f;", "/")
        .replace("&#x2F;", "/")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// `link`, on the page at `address`.
fn target(address: &str, link: &str) -> Target {
    if link.is_empty() || link.starts_with('#') {
        return Target::Outside;
    }
    let app = Url::parse("http://app/").expect("a valid URL");
    let Some(url) = app.join(address).and_then(|page| page.join(link)).ok() else {
        return Target::Outside;
    };
    if url.origin() != app.origin() {
        return Target::Outside;
    }

    let path = url.path().to_string();
    if path.starts_with("/static/") {
        return Target::Static(path);
    }
    let mut kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, value)| {
            KEPT_PARAMETERS.contains(&key.as_ref()) && !(key == "page" && value == "1")
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    kept.sort();
    if kept.is_empty() {
        return Target::App(path);
    }
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(kept)
        .finish();
    Target::App(format!("{path}?{query}"))
}

fn path_of(address: &str) -> &str {
    address.split('?').next().unwrap_or(address)
}

/// A link to an app page for a page's script (`/books/12`), which the copy
/// can't rewrite: the page's file in the copy (`books-12.html`). Only for a
/// page the copy holds.
pub fn href(address: &str) -> String {
    if public_copy() {
        format!("{}.html", flat_name(address))
    } else {
        address.to_string()
    }
}

/// Where the public copy is online (`PUBLIC_SITE_URL`, `https://…`), for
/// the links the app gives out of itself (the tournament's Discord summary);
/// `None` when unset or blank. Exits on an address that isn't `http(s)://`.
pub fn site_from_env() -> Option<String> {
    let value = std::env::var("PUBLIC_SITE_URL").ok()?;
    match parse_site(&value) {
        Ok(site) => site,
        Err(e) => {
            eprintln!("error: PUBLIC_SITE_URL: {e}");
            std::process::exit(2);
        }
    }
}

/// `PUBLIC_SITE_URL`'s value, without its trailing `/`.
pub fn parse_site(value: &str) -> Result<Option<String>, &'static str> {
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        return Ok(None);
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or("not a web address (https://…)")?;
    if rest.is_empty() || rest.contains(char::is_whitespace) || rest.contains(['?', '#']) {
        return Err("not a web address (https://…)");
    }
    Ok(Some(value.to_string()))
}

/// The address on the public site `site` of the copy's page of app page
/// `address`: `/deck-snapshots/4` → `https://…/deck-snapshots-4.html`.
pub fn page_url(site: &str, address: &str) -> String {
    format!("{site}/{}.html", flat_name(address))
}

/// A file name for an address: `/cards?page=2` → `cards-page-2`.
fn flat_name(address: &str) -> String {
    let mut name = String::new();
    for c in address.trim_start_matches('/').chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_matches('-');
    if name.is_empty() {
        "home".to_string()
    } else {
        name.to_string()
    }
}

/// Empty `out` for a new export: a missing or empty folder, or an earlier
/// export (it has the [`MARKER`]); anything else is refused.
fn prepare(out: &Path) -> anyhow::Result<()> {
    if out.exists() {
        let empty = std::fs::read_dir(out)?.next().is_none();
        if !empty && !out.join(MARKER).exists() {
            anyhow::bail!(
                "{} is not an earlier export (no {MARKER} file): choose an empty folder",
                out.display()
            );
        }
        std::fs::remove_dir_all(out)?;
    }
    std::fs::create_dir_all(out)?;
    std::fs::write(
        out.join(MARKER),
        "Written by `backend export-public`: emptied at each export.\n",
    )?;
    Ok(())
}

fn folder_size(dir: &Path) -> std::io::Result<u64> {
    let mut size = 0;
    let mut folders = vec![PathBuf::from(dir)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                folders.push(entry.path());
            } else {
                size += metadata.len();
            }
        }
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::{page_url, parse_site, LADDER};

    #[test]
    fn the_ladder_only_goes_down() {
        for pair in LADDER.windows(2) {
            assert!(pair[1].width <= pair[0].width);
            assert!(pair[1].quality <= pair[0].quality);
            assert!(pair[1] != pair[0]);
        }
    }

    #[test]
    fn the_public_site_address() {
        assert_eq!(parse_site("  "), Ok(None));
        assert_eq!(
            parse_site("https://cards.example.org/\n"),
            Ok(Some("https://cards.example.org".into()))
        );
        assert!(parse_site("cards.example.org").is_err());
        assert!(parse_site("https://").is_err());
        assert!(parse_site("https://a b").is_err());
        assert_eq!(
            page_url("https://cards.example.org", "/deck-snapshots/35"),
            "https://cards.example.org/deck-snapshots-35.html"
        );
    }

    use super::*;

    #[test]
    fn links_point_at_the_copys_files() {
        assert_eq!(
            target("/cards", &decode("?page=2&amp;view=table")),
            Target::App("/cards?page=2&view=table".into())
        );
        assert_eq!(
            target("/cards?page=3", "?page=1"),
            Target::App("/cards".into())
        );
        // filters are not in the copy
        assert_eq!(
            target("/cards", "/cards?rarity=Ultra+Rare&page=2"),
            Target::App("/cards?page=2".into())
        );
        assert_eq!(
            target("/cards/12", "/card-image/3"),
            Target::App("/card-image/3".into())
        );
        assert_eq!(
            target("/books/authors/2", "../series/4"),
            Target::App("/books/series/4".into())
        );
        assert_eq!(
            target("/cards", "/static/css/style.css"),
            Target::Static("/static/css/style.css".into())
        );
        for outside in ["https://cdn.jsdelivr.net/x.js", "#top", "", "mailto:a@b.c"] {
            assert_eq!(target("/cards", outside), Target::Outside, "{outside}");
        }

        assert_eq!(
            flat_name("/cards?page=2&view=table"),
            "cards-page-2-view-table"
        );
        assert_eq!(
            flat_name("/pokemon/card-image/5/fr"),
            "pokemon-card-image-5-fr"
        );
        assert_eq!(flat_name("/"), "home");
        assert_eq!(
            decode("&#x2f;cards&#x2f;12?a=1&amp;b=2"),
            "/cards/12?a=1&b=2"
        );

        let files = HashMap::from([
            ("/cards/12".to_string(), "cards-12.html".to_string()),
            (
                "/card-image/3".to_string(),
                "img/card-image-3.webp".to_string(),
            ),
        ]);
        let html = r#"<a href="&#x2f;cards&#x2f;12"><img src="/card-image/3"></a> <a href="/lots/1">lot</a> <link href="/static/css/a.css"> <a href="https://x.org/">x</a>"#;
        assert_eq!(
            rewrite(html, "/cards", &files),
            r##"<a href="cards-12.html"><img src="img/card-image-3.webp"></a> <a href="#">lot</a> <link href="static/css/a.css"> <a href="https://x.org/">x</a>"##
        );
    }
}
