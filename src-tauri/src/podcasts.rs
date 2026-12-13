//! Local podcast feeds (Navidrome has no podcast API): store feeds in
//! podcasts.json and fetch/parse RSS on demand.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PodcastFeed {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PodcastEpisode {
    pub feed_name: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub image: Option<String>,
}

pub fn load_feeds(path: &Path) -> Vec<PodcastFeed> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_feeds(path: &Path, feeds: &[PodcastFeed]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "podcasts path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(feeds).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

pub fn add_feed(path: &Path, name: &str, url: &str) -> Result<PodcastFeed, String> {
    let url = url.trim();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("feed URL must start with http(s)://".into());
    }
    let mut feeds = load_feeds(path);
    if feeds.iter().any(|f| f.url == url) {
        return Err("feed already added".into());
    }
    let feed = PodcastFeed {
        id: hex::encode(rand::random::<[u8; 6]>()),
        name: if name.trim().is_empty() { "Podcast".into() } else { name.trim().into() },
        url: url.to_owned(),
    };
    feeds.push(feed.clone());
    save_feeds(path, &feeds)?;
    Ok(feed)
}

pub fn remove_feed(path: &Path, id: &str) -> Result<bool, String> {
    let mut feeds = load_feeds(path);
    let before = feeds.len();
    feeds.retain(|f| f.id != id);
    if feeds.len() == before {
        return Ok(false);
    }
    save_feeds(path, &feeds)?;
    Ok(true)
}

// ---- OPML import / export (odd/tasks/podcasts-opml.md, S3/S4) ----

/// What one OPML import produced: the feeds to add (the caller persists
/// them — an import is **additive** and never deletes, `S3`) plus the three
/// numbers the UI must show: added, already existing by URL, and outlines
/// ignored because they carry no `xmlUrl`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportSummary {
    pub added: Vec<PodcastFeed>,
    pub skipped_existing: usize,
    pub ignored: usize,
}

/// Read the `(title, url)` feed pairs of an OPML document.
///
/// Contract (tested black-box in `mod tests`):
/// - every `<outline>` carrying a non-empty `xmlUrl` attribute is a feed, at
///   ANY nesting depth under `<body>` (folders may nest the feeds);
/// - the title is the `title` attribute, falling back to `text` when there is
///   no `title` (gPodder writes both, Podcast Addict often only `text`);
/// - outlines without `xmlUrl` (folder/group outlines) are skipped, not an
///   error;
/// - a document that is not OPML (no `opml` root or no `body` element) or
///   broken XML answers `Err` with a clear message — never a panic. Use
///   `quick_xml` (already a dependency, `check_end_names` on) and a root/body
///   presence check;
/// - pairs come back in document order.
pub fn parse_opml(text: &str) -> Result<Vec<(String, String)>, String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    // Empty text is not a feed list: every real OPML has at least the root.
    if text.trim().is_empty() {
        return Err("OPML vacío o ilegible".into());
    }
    let mut reader = Reader::from_str(text);
    let mut pairs = Vec::new();
    let mut buf = Vec::new();
    // `<opml>` root and `<body>` must both appear (a foreign document is
    // not an OPML feed list).
    let mut saw_opml = false;
    let mut in_body = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                if name.as_ref() == b"opml" {
                    saw_opml = true;
                } else if name.as_ref() == b"body" {
                    in_body = true;
                } else if name.as_ref() == b"outline"
                    && let Some(pair) = outline_pair(&e, reader.decoder())?
                {
                    pairs.push(pair);
                }
            }
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"outline"
                    && let Some(pair) = outline_pair(&e, reader.decoder())?
                {
                    pairs.push(pair);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("OPML ilegible: {e}")),
        }
    }
    if !saw_opml || !in_body {
        return Err("no es un OPML: falta la raíz <opml> o <body>".into());
    }
    Ok(pairs)
}

/// One outline: `(title, url)` when it carries a non-empty `xmlUrl`, `None`
/// for folders (text/title only). `title` wins over `text` (S1 wording).
fn outline_pair(
    e: &quick_xml::events::BytesStart<'_>,
    decoder: quick_xml::Decoder,
) -> Result<Option<(String, String)>, String> {
    let mut title: Option<String> = None;
    let mut text_attr: Option<String> = None;
    let mut xml_url: Option<String> = None;
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"title" => {
                title = Some(attr.decode_and_unescape_value(decoder).unwrap_or_default().into_owned())
            }
            b"text" => {
                text_attr = Some(attr.decode_and_unescape_value(decoder).unwrap_or_default().into_owned())
            }
            b"xmlUrl" | b"xmlurl" => {
                xml_url = Some(attr.decode_and_unescape_value(decoder).unwrap_or_default().into_owned())
            }
            _ => {}
        }
    }
    Ok(match xml_url {
        Some(url) if !url.trim().is_empty() => {
            let name = title.or(text_attr).unwrap_or_else(|| "Podcast".to_string());
            Some((name, url.trim().to_string()))
        }
        _ => None,
    })
}

/// Serialize the feeds as a standard OPML 2.0 document (`S4`: any app must
/// read it — no proprietary attributes).
///
/// The shape is exactly:
/// `<?xml version="1.0" encoding="UTF-8"?>` + `<opml version="2.0"><head>
/// <title>G-Music Podcasts</title></head><body> <outline type="rss"
/// text="…" xmlUrl="…"/> … </body></opml>`, attributes in that order.
/// Title and URL are XML-escaped on write (`&` `<` `>` `"`), so an export
/// re-imported through [`parse_opml`] yields the same pairs.
pub fn write_opml(feeds: &[PodcastFeed]) -> String {
    use std::fmt::Write as _;

    /// Escape the five characters XML requires in attribute values (`S4`: an
    /// export re-imported through `parse_opml` must yield the same pairs).
    fn esc(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                _ => out.push(ch),
            }
        }
        out
    }

    let mut xml = String::new();
    let _ = write!(
        xml,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>G-Music Podcasts</title>\n  </head>\n  <body>\n"
    );
    for feed in feeds {
        let _ = writeln!(
            xml,
            "    <outline type=\"rss\" text=\"{}\" xmlUrl=\"{}\"/>",
            esc(&feed.name),
            esc(&feed.url)
        );
    }
    xml.push_str("  </body>\n</opml>\n");
    xml
}

/// Import an OPML file **additively** against the feeds the app already has
/// (`S3`): reads `path`, feeds whose URL is already in `existing` are skipped
/// (counted in `skipped_existing`), feeds without a URL are counted in
/// `ignored`, and nothing in `existing` is ever removed. The returned
/// `added` feeds get a fresh id (same shape as [`add_feed`]); the caller
/// persists them after its own list.
pub fn import_opml(path: &Path, existing: &[PodcastFeed]) -> Result<ImportSummary, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    let pairs = parse_opml(&text)?;
    // Ids are unique per import (`add_feed` uses the same shape).
    let mut used: std::collections::HashSet<String> =
        existing.iter().map(|f| f.id.clone()).collect();
    let mut added = Vec::new();
    let mut skipped_existing = 0usize;
    for (name, url) in &pairs {
        if existing.iter().any(|f| f.url == *url) {
            skipped_existing += 1;
            continue;
        }
        let mut id = hex::encode(rand::random::<[u8; 6]>());
        while !used.insert(id.clone()) {
            id = hex::encode(rand::random::<[u8; 6]>());
        }
        added.push(PodcastFeed {
            id,
            name: if name.trim().is_empty() { "Podcast".into() } else { name.clone() },
            url: url.clone(),
        });
    }
    // Outlines without a URL: folders, category nodes. `ignored` is the
    // document's total minus the feeds we resolved.
    let total_outlines = count_outlines(&text)?;
    let ignored = total_outlines.saturating_sub(pairs.len());
    Ok(ImportSummary {
        added,
        skipped_existing,
        ignored,
    })
}

/// Total `<outline>` elements in the document (any form), so the import can
/// report how many carried no URL without a second parser pass in the caller.
fn count_outlines(text: &str) -> Result<usize, String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    let mut reader = Reader::from_str(text);
    let mut count = 0usize;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"outline" {
                    count += 1;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("OPML ilegible: {e}")),
        }
    }
    Ok(count)
}

/// One parsed episode: title, media URL and optional artwork.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParsedEpisode {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub image: Option<String>,
}

/// Parse an RSS document into episodes (title, enclosure url + artwork).
pub fn parse_rss_full(xml: &str) -> Vec<ParsedEpisode> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut episodes = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_image: Option<String> = None;
    let mut channel_image: Option<String> = None;
    let mut in_item = false;

    fn href(event: &quick_xml::events::BytesStart) -> Option<String> {
        for attr in event.attributes().flatten() {
            if attr.key.as_ref() == b"href" {
                return Some(String::from_utf8_lossy(&attr.value).to_string());
            }
        }
        None
    }

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if e.name().as_ref() == b"item" {
                    in_item = true;
                    current_title = None;
                    current_image = None;
                } else if e.name().as_ref() == b"itunes:image"
                    && let Some(url) = href(&e) {
                        if in_item {
                            current_image = Some(url);
                        } else {
                            channel_image = Some(url);
                        }
                    }
            }
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"itunes:image"
                    && let Some(url) = href(&e) {
                        if in_item {
                            current_image = Some(url);
                        } else {
                            channel_image = Some(url);
                        }
                    }
                if in_item && e.name().as_ref() == b"enclosure" {
                    let mut url = String::new();
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"url" {
                            url = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                    if !url.is_empty() {
                        episodes.push(ParsedEpisode {
                            title: current_title.clone().unwrap_or_else(|| "Episode".into()),
                            url,
                            image: current_image.clone().or_else(|| channel_image.clone()),
                        });
                    }
                }
            }
            Ok(Event::Text(t)) if in_item => {
                if current_title.is_none() {
                    current_title = Some(t.unescape().unwrap_or_default().to_string());
                }
            }
            Ok(Event::End(e)) if e.name().as_ref() == b"item" => {
                in_item = false;
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    episodes
}

/// Backwards-compatible pair form (title, url).
#[cfg(test)]
pub fn parse_rss(xml: &str) -> Vec<(String, String)> {
    parse_rss_full(xml)
        .into_iter()
        .map(|episode| (episode.title, episode.url))
        .collect()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let parent = path
        .parent()
        .ok_or_else(|| "podcast state path has no parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let handle = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    handle
        .set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

/// Playback position per episode URL, in seconds.
pub fn load_progress(path: &Path) -> std::collections::BTreeMap<String, u32> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Default::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Store a position; 0 marks the episode finished and drops the entry.
pub fn save_progress(path: &Path, url: &str, seconds: u32) -> Result<(), String> {
    let mut map = load_progress(path);
    if seconds == 0 {
        if map.remove(url).is_none() {
            return Ok(());
        }
    } else {
        map.insert(url.to_owned(), seconds);
    }
    write_json(path, &map)
}

/// URL -> cached file path.
pub fn load_cached(path: &Path) -> std::collections::BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Default::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn record_cached(path: &Path, url: &str, file: &str) -> Result<(), String> {
    let mut map = load_cached(path);
    map.insert(url.to_owned(), file.to_owned());
    write_json(path, &map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn feeds_roundtrip_add_remove() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("podcasts.json");
        let feed = add_feed(&path, "My Show", "https://example.com/feed.xml").unwrap();
        assert_eq!(load_feeds(&path).len(), 1);
        assert!(add_feed(&path, "dup", "https://example.com/feed.xml").is_err());
        assert!(add_feed(&path, "bad", "ftp://nope").is_err());
        assert!(remove_feed(&path, &feed.id).unwrap());
        assert!(load_feeds(&path).is_empty());
    }

    #[test]
    fn rss_parses_titles_and_enclosures() {
        let xml = r#"<rss><channel>
          <item><title>Ep 1</title><enclosure url="https://cdn/1.mp3" type="audio/mpeg"/></item>
          <item><title>Ep 2</title><enclosure url="https://cdn/2.mp3"/></item>
        </channel></rss>"#;
        let eps = parse_rss(xml);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].0, "Ep 1");
        assert_eq!(eps[1].1, "https://cdn/2.mp3");
    }

    #[test]
    fn rss_parses_channel_and_item_images() {
        let xml = r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel>
          <itunes:image href="https://cdn/show.jpg"/>
          <item><title>Ep 1</title><enclosure url="https://cdn/1.mp3"/></item>
          <item>
            <title>Ep 2</title>
            <itunes:image href="https://cdn/ep2.jpg"/>
            <enclosure url="https://cdn/2.mp3"/>
          </item>
        </channel></rss>"#;
        let eps = parse_rss_full(xml);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].image.as_deref(), Some("https://cdn/show.jpg"));
        assert_eq!(eps[1].image.as_deref(), Some("https://cdn/ep2.jpg"));
    }

    #[test]
    fn progress_roundtrip_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("podcast_progress.json");
        save_progress(&path, "https://cdn/1.mp3", 1234).unwrap();
        save_progress(&path, "https://cdn/2.mp3", 30).unwrap();
        let map = load_progress(&path);
        assert_eq!(map.get("https://cdn/1.mp3"), Some(&1234));
        // finishing an episode clears its entry
        save_progress(&path, "https://cdn/1.mp3", 0).unwrap();
        assert!(!load_progress(&path).contains_key("https://cdn/1.mp3"));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn cache_map_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("podcast_cache.json");
        record_cached(&path, "https://cdn/1.mp3", "/cache/a.mp3").unwrap();
        record_cached(&path, "https://cdn/2.mp3", "/cache/b.mp3").unwrap();
        let map = load_cached(&path);
        assert_eq!(map.get("https://cdn/1.mp3").map(String::as_str), Some("/cache/a.mp3"));
        assert_eq!(map.len(), 2);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // ---- OPML import / export (odd/tasks/podcasts-opml.md) ----

    /// A realistic gPodder export: a folder outline (no `xmlUrl`), a nested
    /// sub-folder, `title` overriding `text`, and one feed outline directly
    /// under `<body>`.
    const GPODDER_OPML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>gPodder subscriptions</title><dateCreated>Mon, 01 Jan 2024</dateCreated></head>
  <body>
    <outline text="Podcasts" title="Podcasts">
      <outline text="Tech" title="Tech Weekly" type="rss" xmlUrl="https://feeds.example.com/tech.xml" htmlUrl="https://example.com/tech"/>
      <outline text="Deep">
        <outline text="ignored label" title="History Hour" type="rss" xmlUrl="https://cdn.example.org/history.rss"/>
      </outline>
    </outline>
    <outline text="Solo Feed" type="rss" xmlUrl="https://solo.example/feed.xml"/>
  </body>
</opml>"#;

    fn feed(id: &str, name: &str, url: &str) -> PodcastFeed {
        PodcastFeed { id: id.to_string(), name: name.to_string(), url: url.to_string() }
    }

    #[test]
    fn opml_parses_feed_outlines_at_any_nesting_depth() {
        let pairs = parse_opml(GPODDER_OPML).unwrap();
        assert_eq!(
            pairs,
            vec![
                (
                    "Tech Weekly".to_string(),
                    "https://feeds.example.com/tech.xml".to_string()
                ),
                (
                    "History Hour".to_string(),
                    "https://cdn.example.org/history.rss".to_string()
                ),
                ("Solo Feed".to_string(), "https://solo.example/feed.xml".to_string()),
            ]
        );
    }

    #[test]
    fn opml_with_no_feed_outlines_parses_to_zero_entries() {
        let xml = r#"<?xml version="1.0"?>
<opml version="2.0"><head><title>empty</title></head>
<body><outline text="just a folder"/><outline text="another one"></outline></body></opml>"#;
        let pairs = parse_opml(xml).expect("an OPML with no feeds is not an error");
        assert_eq!(pairs, vec![]);
    }

    #[test]
    fn opml_malformed_or_foreign_document_reports_error() {
        // Not OPML at all: no <opml> root, no <body>.
        assert!(parse_opml("esto no es un OPML").is_err());
        // Cut off inside a tag: broken XML must answer Err, never panic.
        assert!(parse_opml("<opml version=\"2.0\"><body><outline xmlUrl=").is_err());
        // Empty text is not a feed list either.
        assert!(parse_opml("").is_err());
    }

    #[test]
    fn write_opml_escapes_special_characters_in_titles() {
        let feeds = vec![feed("a1", "Tom & \"Jerry\" <live>", "https://t.example/f.xml")];
        let xml = write_opml(&feeds);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<opml version=\"2.0\">"));
        assert!(
            xml.contains("text=\"Tom &amp; &quot;Jerry&quot; &lt;live&gt;\""),
            "title not escaped in: {xml}"
        );
        assert!(xml.contains("xmlUrl=\"https://t.example/f.xml\""));
        assert!(xml.contains("type=\"rss\""));
        // The raw special characters must not survive unescaped anywhere.
        assert!(!xml.contains("Tom & \""), "unescaped title leaked into: {xml}");
    }

    #[test]
    fn importing_the_same_opml_twice_adds_nothing_the_second_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("subs.opml");
        std::fs::write(&path, GPODDER_OPML).unwrap();
        let first = import_opml(&path, &[]).unwrap();
        assert_eq!(first.added.len(), 3, "every feed outline of the file arrives");
        assert!(first.added.iter().all(|f| !f.id.is_empty()), "imported feeds get an id");
        assert_eq!(first.skipped_existing, 0);
        assert_eq!(first.ignored, 2, "the two folder outlines carry no xmlUrl");
        let second = import_opml(&path, &first.added).unwrap();
        assert_eq!(second.added, vec![], "an import never duplicates (S3)");
        assert_eq!(second.skipped_existing, 3);
        assert_eq!(second.ignored, 2);
    }

    #[test]
    fn import_deduplicates_by_url_and_never_removes_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("subs.opml");
        std::fs::write(&path, GPODDER_OPML).unwrap();
        let existing = vec![
            feed("old1", "Tech Weekly (otro nombre)", "https://feeds.example.com/tech.xml"),
            feed("keep", "Unrelated Show", "https://other.example/feed.xml"),
        ];
        let summary = import_opml(&path, &existing).unwrap();
        let urls: Vec<&str> = summary.added.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(
            urls,
            vec!["https://cdn.example.org/history.rss", "https://solo.example/feed.xml"]
        );
        assert_eq!(summary.added[0].name, "History Hour");
        assert_eq!(summary.skipped_existing, 1, "same URL is the same feed, name or not");
        // Additive contract (S3): the call itself removes nothing and changes
        // no existing entry; the caller appends `added` to its own list.
        assert_eq!(existing.len(), 2);
    }

    #[test]
    fn exported_opml_reparses_to_the_same_titles_and_urls() {
        let feeds = vec![
            feed("1", "Plain Show", "https://a.example/feed.xml"),
            feed(
                "2",
                "Tom & \"Jerry\" <live> &amp; co",
                "https://b.example/f?a=1&b=2",
            ),
        ];
        let pairs = parse_opml(&write_opml(&feeds)).expect("our export is valid OPML");
        assert_eq!(
            pairs,
            vec![
                ("Plain Show".to_string(), "https://a.example/feed.xml".to_string()),
                (
                    "Tom & \"Jerry\" <live> &amp; co".to_string(),
                    "https://b.example/f?a=1&b=2".to_string()
                ),
            ]
        );
    }

    #[test]
    fn import_counts_outlines_without_url_as_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mixed.opml");
        std::fs::write(
            &path,
            r#"<?xml version="1.0"?>
<opml version="2.0"><head><title>t</title></head><body>
  <outline text="Folder A"/>
  <outline text="Real" type="rss" xmlUrl="https://r.example/feed.xml"/>
  <outline text="Folder B" title="no url either"/>
</body></opml>"#,
        )
        .unwrap();
        let summary = import_opml(&path, &[]).unwrap();
        assert_eq!(summary.added.len(), 1);
        assert_eq!(summary.added[0].url, "https://r.example/feed.xml");
        assert_eq!(summary.skipped_existing, 0);
        assert_eq!(summary.ignored, 2, "the two url-less outlines are reported");
    }
}
