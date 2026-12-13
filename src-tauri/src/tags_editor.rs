//! Tag editing for local files (MusicBee-style quick metadata edit).
//! Original file is modified in place (preserve embedded art when present).
//!
//! Album artwork can also be written into the files: [`embed_cover`] puts one
//! image into a single track and [`embed_album_cover`] into every track of an
//! album. Neither ever writes a user file in place — see [`rewrite_via_temp`]
//! for the mechanism and its safety contract.

use base64::Engine;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// One arbitrary tag item of a file: the tag's own name and its text value.
///
/// The Etiquetas tab lists what the fifteen fixed fields do not own and writes
/// it back through the same pair, so the read and the write cannot drift apart.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TagItemPair {
    pub name: String,
    pub value: String,
}

/// Fixed tag fields to write into a file.
///
/// Every field is optional, and **absent means "leave this tag alone"**. A
/// value that is present is written; a tag is removed only when its name is
/// listed in [`TagPatch::clear`]. That list is not redundant: over IPC a field
/// sent as `null` and a field not sent at all both arrive as `None` on
/// `Option<T>`, so "empty this tag" cannot be expressed with a value — it needs
/// a name of its own.
pub struct TagPatch {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub disc: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_total: Option<u32>,
    /// The sello: `PUBLISHER` on Vorbis, and on ID3v2 the one `TPUB` frame
    /// (written as `Publisher`, answered by the library read as `Label`).
    ///
    /// MP4 maps no publisher in lofty, so writing **or** clearing this field
    /// there is a silent no-op: the value never reaches the file, and there is
    /// nothing a clear could remove. That is a documented limit of the format
    /// mapping, not a mapping to invent here.
    pub publisher: Option<String>,
    pub composer: Option<String>,
    pub conductor: Option<String>,
    pub comments: Option<String>,
    pub grouping: Option<String>,
    /// The three values the Orden tab writes (S8), under the file's own sort
    /// tags: `TITLESORT`/`ARTISTSORT`/`ALBUMSORT` on Vorbis, `TSOT`/`TSOP`/
    /// `TSOA` on ID3v2, `sonm`/`soar`/`soal` on MP4.
    ///
    /// They are values of the **file**, not of the catalog: [`crate::library`]
    /// reads them back and prefers them over the ordering key it derives from
    /// the title, the artist and the album, so what the user typed here is what
    /// the library actually sorts by. Absent leaves the tag alone; a blank
    /// value is read back as "no override", which is why emptying these boxes
    /// goes through [`TagPatch::clear`] instead of a value.
    pub title_sort: Option<String>,
    pub artist_sort: Option<String>,
    pub album_sort: Option<String>,
    /// Names of fixed fields to remove from the tag; absent = remove none.
    ///
    /// The names are the patch's own keys — the dialog's spelling, the one the
    /// patch uses on the wire (`albumArtist`, `trackTotal`, `discTotal`) — so a
    /// field is named the same way whether it is written or cleared. Any other
    /// name is a refusal, never a silent skip.
    pub clear: Option<Vec<String>>,
    /// Arbitrary `(name, value)` tags to write; absent = leave them alone.
    pub custom: Option<Vec<TagItemPair>>,
    /// Names to delete; absent = delete nothing.
    pub custom_remove: Option<Vec<String>>,
}

impl TagPatch {
    /// True when no field would be changed.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.artist.is_none()
            && self.album.is_none()
            && self.genre.is_none()
            && self.album_artist.is_none()
            && self.year.is_none()
            && self.track.is_none()
            && self.disc.is_none()
            && self.track_total.is_none()
            && self.disc_total.is_none()
            && self.publisher.is_none()
            && self.composer.is_none()
            && self.conductor.is_none()
            && self.comments.is_none()
            && self.grouping.is_none()
            && self.title_sort.is_none()
            && self.artist_sort.is_none()
            && self.album_sort.is_none()
            && self.clear.as_ref().is_none_or(|names| names.is_empty())
            && self.custom.as_ref().is_none_or(|items| items.is_empty())
            && self.custom_remove.as_ref().is_none_or(|names| names.is_empty())
    }
}

/// True for the keys one of the fifteen fixed fields owns **in this file's
/// format**.
///
/// The Etiquetas tab lists the *other* items — the same data must not appear
/// twice — and the custom write path refuses these names, so a free-form pair
/// can never overwrite a field the properties tab is in charge of.
///
/// The tag type is part of the question because one key is not one field
/// everywhere: on ID3v2 `TPUB` is **both** `Publisher` and `Label` (lofty's map
/// answers that frame id with `Label`), so the sello field writes the first and
/// the file reads it back as the second. Miss either one on an MP3 and the tab
/// offers the sello as a custom row, which rewrites or erases it. That alias is
/// ID3v2's alone: Vorbis keeps the sello in `PUBLISHER` and lets `LABEL` /
/// `ORGANIZATION` be items of their own, and MP4 has no publisher mapping at
/// all, so `----:com.apple.iTunes:LABEL` is a plain free-form item there.
/// Fixing `Label` whatever the format hid three items a FLAC and an M4A can
/// edit.
fn is_fixed_item(tag_type: TagType, key: &ItemKey) -> bool {
    if matches!(
        key,
        ItemKey::TrackTitle
            | ItemKey::TrackArtist
            | ItemKey::AlbumArtist
            | ItemKey::AlbumTitle
            | ItemKey::Genre
            | ItemKey::Year
            // `Tag::year()` reads `DATE` when `YEAR` is absent, and that is the
            // key a FLAC usually carries: the year field owns both.
            | ItemKey::RecordingDate
            | ItemKey::TrackNumber
            | ItemKey::TrackTotal
            | ItemKey::DiscNumber
            | ItemKey::DiscTotal
            | ItemKey::Publisher
            | ItemKey::Composer
            | ItemKey::Conductor
            | ItemKey::Comment
            | ItemKey::ContentGroup
    ) {
        return true;
    }
    tag_type == TagType::Id3v2 && matches!(key, ItemKey::Label)
}

/// Plain names of the fifteen fixed fields, whatever the file's format calls
/// them (`TIT2` on ID3v2, `TITLE` on Vorbis/APE).
///
/// The format's own namespace is what [`is_fixed_item`] checks, but a user
/// typing `TITLE` into an MP3 must not get a second title next to the real one
/// under a TXXX frame: the plain names of the fields are refused too.
///
/// Only plain names belong here. A format's own spelling of the sello (`TPUB`, a
/// `----:mean:name` item) is decided by [`is_fixed_item`], which knows the frame:
/// the same spelling is a fixed field in one format and an unrelated item in
/// another.
const FIXED_NAMES: [&str; 21] = [
    "TITLE",
    "ARTIST",
    "ALBUMARTIST",
    "ALBUM ARTIST",
    "ALBUM",
    "GENRE",
    "YEAR",
    "DATE",
    "GROUPING",
    "TRACKNUMBER",
    "TRACK",
    "TRACKTOTAL",
    "TOTALTRACKS",
    "DISCNUMBER",
    "DISC",
    "DISCTOTAL",
    "TOTALDISCS",
    "PUBLISHER",
    "COMPOSER",
    "CONDUCTOR",
    "COMMENT",
];

/// The file's tag items that the fifteen fixed fields of [`TagPatch`] do not
/// own, as `(name, value)` pairs the Etiquetas tab can show, edit and remove.
///
/// The name is the tag's own key for the file's format (`MY_RATING`, a
/// free-form `----:mean:name` item), which is what a tag editor shows and what
/// [`TagPatch::custom`] writes back: the same name goes through
/// [`custom_item_key`]. That is the point of routing the listing through the
/// writer's own predicate: the tab re-sends **every** row it lists, so a pair
/// that was shown but refused would make the file impossible to save from the
/// dialog, and a pair shown but silently dropped would disappear on the next
/// read. A file without a tag answers an empty list instead of an error — it
/// simply has nothing to show.
pub fn tag_items(path: &Path) -> Result<Vec<TagItemPair>, String> {
    if !path.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    let file = lofty::read_from_path(path).map_err(|e| format!("reading tags: {e}"))?;
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Ok(Vec::new());
    };
    let tag_type = tag.tag_type();
    let mut items: Vec<TagItemPair> = Vec::new();
    for item in tag.items() {
        // Only text: the editor writes text, and a binary or locator item shown
        // through a lossy conversion would be written back as that value on the
        // next save.
        let ItemValue::Text(value) = item.value() else {
            continue;
        };
        // A row with no value cannot be saved back — the writers drop it while
        // reporting success, so [`edit_tags`] refuses it — and listing it would
        // make the file impossible to save from the dialog.
        if value.trim().is_empty() {
            continue;
        }
        let Some(name) = item.key().map_key(tag_type, true) else {
            continue;
        };
        // One authority for "the tab shows it" and "the writer accepts it".
        let Ok(key) = custom_item_key(tag_type, name) else {
            continue;
        };
        // And spelled the way the writer resolves it, so a name another tagger
        // padded with spaces cannot become a second name on the next save.
        let Some(name) = key.map_key(tag_type, true) else {
            continue;
        };
        items.push(TagItemPair { name: name.to_owned(), value: value.clone() });
    }
    Ok(items)
}

/// Resolve the key a custom name is written under, or refuse it.
///
/// This is the **single authority** on what a free-form name is: [`tag_items`]
/// lists a pair only when this function would accept it, so everything the
/// Etiquetas tab shows can always be written back and removed.
///
/// Only genuinely free-form items are writable, and not every format can carry
/// one:
///
/// - the fifteen fixed fields are refused: they belong to the properties tab,
/// - a *typed* key is refused too. The format owns the name (`TSSE`, `TDOR`,
///   `TMCL`, a Vorbis `MOOD`), so whether such a pair survives is the writer's
///   decision, not ours: `TSSE` and a Vorbis `MOOD` do round-trip today, a bad
///   `TDOR` value leaves a tag that no longer reads, and `TMCL` is dropped
///   without a word. A row this tab lists must be savable, and that cannot be
///   promised for a name the format parses, so the whole class is refused —
///   including the names that do round-trip. It is one rule, not a blacklist of
///   the names known to break,
/// - ID3v2 refuses a four-character name, which is its frame-id namespace
///   (`MOOD` would be written as a raw frame id, and a raw frame that does not
///   start with `T`/`W` is not read back as a tag item — the pair would vanish),
/// - Vorbis comments only accept printable ASCII without `=` and MP4 free-form
///   items are spelled `----:mean:name`: lofty drops anything else while the
///   save still reports success,
/// - every other tag type (Id3v1, RIFF INFO, APE, the AIFF text chunks) is
///   refused: nothing here pins how such a tag would carry a free-form name, so
///   writing one could vanish without a word. That is about the tag the file
///   already carries: [`edit_tags`] attaches a fresh ID3v2 tag to a WAV/AIFF
///   without one, so a free-form pair does work there.
fn custom_item_key(tag_type: TagType, name: &str) -> Result<ItemKey, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a tag name cannot be empty".into());
    }
    let key = ItemKey::from_key(tag_type, name);
    if is_fixed_item(tag_type, &key)
        || FIXED_NAMES
            .iter()
            .any(|fixed| fixed.eq_ignore_ascii_case(name))
    {
        return Err(format!(
            "'{name}' is a fixed field: edit it in the properties tab"
        ));
    }
    // `Label` is the one typed key this list edits: on Vorbis and MP4 it is an
    // item of its own (the sello there is `PUBLISHER`; MP4 has none), and the
    // key must be the one the reader answers, or the removal would look for a
    // name no item carries. ID3v2 never gets here: [`is_fixed_item`] refuses
    // `Label` there.
    if !matches!(key, ItemKey::Unknown(_) | ItemKey::Label) {
        return Err(format!(
            "'{name}' is a typed tag this list does not edit"
        ));
    }
    match tag_type {
        // Four characters is an ID3v2 frame id, not a free tag name.
        TagType::Id3v2 if name.chars().count() == 4 => Err(format!(
            "'{name}' is four characters, which ID3v2 reads as a frame id: pick another name"
        )),
        TagType::VorbisComments if !vorbis_key_ok(name) => Err(format!(
            "'{name}' is not a valid Vorbis comment name: printable ASCII and no '='"
        )),
        // An MP4 free-form item is `----:mean:name`; a bare name would have to
        // become a fourcc, which only four characters fit.
        TagType::Mp4Ilst if !name.starts_with("----") || name.split(':').count() != 3 => {
            Err(format!(
                "'{name}' is not an MP4 free-form item: name it like ----:com.apple.iTunes:{}",
                name
            ))
        }
        // The resolved key, not a fresh `Unknown`: a name the format spells as
        // a typed item has to be written and removed under that same key.
        TagType::Id3v2 | TagType::VorbisComments | TagType::Mp4Ilst => Ok(key),
        _ => Err(format!(
            "'{name}' cannot be stored as a free-form tag in this file's tag format"
        )),
    }
}

/// The rule lofty applies to a Vorbis comment key before writing it.
fn vorbis_key_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| (0x20..=0x7D).contains(&byte) && byte != b'=')
}

/// Put one validated custom pair into the tag.
///
/// [`custom_item_key`] answers the key the file's own map gives for the name —
/// [`ItemKey::Unknown`] for a genuinely free-form pair, or the reader's own
/// typed key for an item the format spells that way (`Label` on Vorbis and
/// MP4) — so the key that goes in is the key that comes back out. That, and not
/// the shape rules, is what keeps the value: a free-form item has no parse step
/// on either side, while the shape rules only decide whether the writer can
/// store the name at all. A pair whose value is empty survives nothing, which
/// is why [`edit_tags`] refuses it instead of reporting a save.
///
/// `Tag::insert` refuses a key the tag type has no mapping for, so the way in is
/// `insert_unchecked`, which also replaces an item of the same key.
fn write_custom_item(tag: &mut Tag, key: ItemKey, value: String) {
    tag.insert_unchecked(TagItem::new(key, ItemValue::Text(value)));
}

/// Names of the fields [`TagPatch::clear`] can remove, in the dialog's own
/// spelling and order: the fifteen Propiedades fields
/// (`TAG_FIELD_KEYS` in `app/api/tag-fields.ts`) plus the three Orden ones.
///
/// The Orden values are listed here for the same reason as the rest: emptying a
/// box has to be expressible over IPC, where a `null` value and an absent one
/// are the same thing.
const CLEAR_NAMES: [&str; 18] = [
    "title",
    "artist",
    "albumArtist",
    "album",
    "year",
    "grouping",
    "track",
    "trackTotal",
    "disc",
    "discTotal",
    "publisher",
    "composer",
    "conductor",
    "genre",
    "comments",
    "titleSort",
    "artistSort",
    "albumSort",
];

/// One field a [`TagPatch::clear`] name asks to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClearField {
    Title,
    Artist,
    AlbumArtist,
    Album,
    Year,
    Grouping,
    Track,
    TrackTotal,
    Disc,
    DiscTotal,
    Publisher,
    Composer,
    Conductor,
    Genre,
    Comments,
    /// The three Orden fields (S8): the file's own sort tags.
    TitleSort,
    ArtistSort,
    AlbumSort,
}

/// Resolve one [`TagPatch::clear`] name, or refuse it.
///
/// Only the fixed fields of the patch can be cleared here: a free-form item has
/// its own list ([`TagPatch::custom_remove`]), and anything else the caller
/// sends is a bug in the payload, not a tag to delete.
fn clear_field(name: &str) -> Result<ClearField, String> {
    let name = name.trim();
    Ok(match name {
        "title" => ClearField::Title,
        "artist" => ClearField::Artist,
        "albumArtist" => ClearField::AlbumArtist,
        "album" => ClearField::Album,
        "year" => ClearField::Year,
        "grouping" => ClearField::Grouping,
        "track" => ClearField::Track,
        "trackTotal" => ClearField::TrackTotal,
        "disc" => ClearField::Disc,
        "discTotal" => ClearField::DiscTotal,
        "publisher" => ClearField::Publisher,
        "composer" => ClearField::Composer,
        "conductor" => ClearField::Conductor,
        "genre" => ClearField::Genre,
        "comments" => ClearField::Comments,
        "titleSort" => ClearField::TitleSort,
        "artistSort" => ClearField::ArtistSort,
        "albumSort" => ClearField::AlbumSort,
        other => {
            return Err(format!(
                "'{other}' is not a fixed tag field to clear: expected one of {}",
                CLEAR_NAMES.join(", ")
            ));
        }
    })
}

/// Remove one fixed field from the tag.
///
/// The numeric fields use lofty's own removals (`remove_year` clears both `Year`
/// and the `RecordingDate` the setter writes on some formats, and the number
/// pairs clear their half of the frame/atom); a text field is removed under the
/// key the setter writes.
fn clear_fixed_field(tag: &mut Tag, field: ClearField) {
    match field {
        ClearField::Title => tag.remove_title(),
        ClearField::Artist => tag.remove_artist(),
        ClearField::Album => tag.remove_album(),
        ClearField::Genre => tag.remove_genre(),
        ClearField::Year => tag.remove_year(),
        ClearField::Track => tag.remove_track(),
        ClearField::TrackTotal => tag.remove_track_total(),
        ClearField::Disc => tag.remove_disk(),
        ClearField::DiscTotal => tag.remove_disk_total(),
        ClearField::Comments => tag.remove_comment(),
        ClearField::AlbumArtist => tag.remove_key(&ItemKey::AlbumArtist),
        ClearField::Grouping => tag.remove_key(&ItemKey::ContentGroup),
        ClearField::Composer => tag.remove_key(&ItemKey::Composer),
        ClearField::Conductor => tag.remove_key(&ItemKey::Conductor),
        // The Orden values live under the file's own sort keys, which is what
        // `library.rs` reads back: removing any other key would report a clear
        // that leaves the override in place.
        ClearField::TitleSort => tag.remove_key(&ItemKey::TrackTitleSortOrder),
        ClearField::ArtistSort => tag.remove_key(&ItemKey::TrackArtistSortOrder),
        ClearField::AlbumSort => tag.remove_key(&ItemKey::AlbumTitleSortOrder),
        ClearField::Publisher => {
            tag.remove_key(&ItemKey::Publisher);
            // ID3v2 has one `TPUB` frame for the sello: the setter writes
            // `Publisher` and the reader answers it as `Label` (see
            // [`is_fixed_item`]), so removing only the write key would leave
            // the old sello in the file. `LABEL` / `ORGANIZATION` on Vorbis and
            // the MP4 free-form `LABEL` are items of their own there and stay.
            // MP4 has no publisher mapping at all, so there the removal above
            // removes nothing — see [`TagPatch::publisher`].
            if tag.tag_type() == TagType::Id3v2 {
                tag.remove_key(&ItemKey::Label);
            }
        }
    }
}

/// Apply the given patches to the file's primary tag. Missing tag is created.
pub fn edit_tags(path: &Path, patch: TagPatch) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    let mut file = lofty::probe::Probe::open(path)
        .map_err(|e| format!("reading tags: {e}"))?
        .read()
        .map_err(|e| format!("reading tags: {e}"))?;
    {
        // Use the existing tag or attach a fresh one before editing.
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
        }
        let tag = if let Some(t) = file.primary_tag_mut() {
            t
        } else if let Some(t) = file.first_tag_mut() {
            t
        } else {
            return Err("no writable tag".into());
        };
        let tag_type = tag.tag_type();
        // Every name is resolved before anything is applied: an unknown name is
        // a refusal, never a save that cleared half of what it was given. The
        // removals come before the values, so a field sent with both a value
        // and a clear keeps the value — the same rule the custom list follows.
        let mut clears: Vec<ClearField> = Vec::new();
        for name in patch.clear.iter().flatten() {
            clears.push(clear_field(name)?);
        }
        for field in clears {
            clear_fixed_field(tag, field);
        }
        if let Some(title) = &patch.title {
            let _ = tag.insert_text(ItemKey::TrackTitle, title.clone());
        }
        if let Some(artist) = &patch.artist {
            let _ = tag.insert_text(ItemKey::TrackArtist, artist.clone());
        }
        if let Some(album) = &patch.album {
            let _ = tag.insert_text(ItemKey::AlbumTitle, album.clone());
        }
        if let Some(genre) = &patch.genre {
            let _ = tag.insert_text(ItemKey::Genre, genre.clone());
        }
        if let Some(album_artist) = &patch.album_artist {
            let _ = tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
        }
        if let Some(year) = patch.year {
            tag.set_year(year);
        }
        if let Some(track) = patch.track {
            tag.set_track(track);
        }
        if let Some(disc) = patch.disc {
            tag.set_disk(disc);
        }
        if let Some(total) = patch.track_total {
            tag.set_track_total(total);
        }
        if let Some(total) = patch.disc_total {
            tag.set_disk_total(total);
        }
        for (key, value) in [
            (ItemKey::Publisher, &patch.publisher),
            (ItemKey::Composer, &patch.composer),
            (ItemKey::Conductor, &patch.conductor),
            (ItemKey::Comment, &patch.comments),
            (ItemKey::ContentGroup, &patch.grouping),
            // The Orden values (S8) ride the same write: the file keeps its own
            // answer to "sort this artist as …" and the catalog reads it back.
            (ItemKey::TrackTitleSortOrder, &patch.title_sort),
            (ItemKey::TrackArtistSortOrder, &patch.artist_sort),
            (ItemKey::AlbumTitleSortOrder, &patch.album_sort),
        ] {
            if let Some(text) = value {
                let _ = tag.insert_text(key, text.clone());
            }
        }
        // The custom pairs ride the same write as the fixed fields. Every name
        // is resolved before anything is applied: a name the format cannot
        // carry is a refusal, never a silent skip of one pair inside an
        // otherwise successful save.
        if patch.custom.is_some() || patch.custom_remove.is_some() {
            let mut writes: Vec<(ItemKey, String)> = Vec::new();
            for pair in patch.custom.iter().flatten() {
                let key = custom_item_key(tag_type, &pair.name)?;
                // An empty value is not a tag: the Vorbis and MP4 writers drop
                // the row and the save still reports success, so it would be
                // "saved" and gone on the next read. Say so instead.
                if pair.value.trim().is_empty() {
                    return Err(format!("'{}' has no value", pair.name.trim()));
                }
                writes.push((key, pair.value.clone()));
            }
            let mut removals: Vec<ItemKey> = Vec::new();
            for name in patch.custom_remove.iter().flatten() {
                removals.push(custom_item_key(tag_type, name)?);
            }
            // Removals first, values after: a name the caller dropped and
            // re-added in the same save keeps the value it sent, instead of
            // being deleted by the removal that came second.
            for key in removals {
                tag.remove_key(&key);
            }
            for (key, value) in writes {
                write_custom_item(tag, key, value);
            }
        }
    }
    file.save_to_path(
        path,
        lofty::config::WriteOptions::default(),
    )
    .map_err(|e| format!("saving tags: {e}"))?;
    Ok(())
}

/// Largest cover accepted from the UI. The online lookup already caps a
/// download at 6 MiB, so anything bigger is a caller bug, not artwork.
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// Uniqueness for the temporary copy (same file written twice in a session).
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Result of writing a cover into one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverWrite {
    /// The picture was written into the file.
    Written,
    /// The file already carried artwork: nothing was touched.
    Skipped,
}

/// Honest per-file summary of an album-level cover write.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct CoverWriteSummary {
    pub written: usize,
    pub skipped: usize,
    /// `path: reason` for every file that could not be written.
    pub failed: Vec<String>,
}

/// MIME of a cover, sniffed from its magic bytes.
///
/// The three types a tag can honestly carry are PNG, JPEG and GIF; anything
/// else (WebP, BMP, a text body) is refused instead of being stored under a
/// MIME the file does not have.
fn image_mime(bytes: &[u8]) -> Result<MimeType, String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Ok(MimeType::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Ok(MimeType::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Ok(MimeType::Gif)
    } else {
        Err("the cover image is not a PNG, JPEG or GIF".into())
    }
}

/// Validate a cover payload and return the type its bytes describe.
fn validate_cover(image: &[u8]) -> Result<MimeType, String> {
    if image.is_empty() {
        return Err("the cover image is empty".into());
    }
    if image.len() > MAX_IMAGE_BYTES {
        return Err(format!("the cover image is larger than {MAX_IMAGE_BYTES} bytes"));
    }
    image_mime(image)
}

/// Canonical file that will really receive the artwork, checked against the
/// music folders.
///
/// A symlinked track is **followed**: the link stays a link and its target is
/// what gets rewritten. Replacing the link itself would leave the real file
/// without artwork and turn the library entry into an independent copy. A
/// target that does not resolve, or that resolves outside every [`roots`]
/// entry, is refused before anything is read or written.
fn resolve_cover_target(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    match std::fs::metadata(path) {
        Ok(_) => {}
        // `is_within` canonicalizes, so a path that is simply gone used to be
        // reported as an escape. Name it for what it is.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("file not found: {}", path.display()));
        }
        Err(error) => return Err(format!("reading '{}': {error}", path.display())),
    }
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("resolving '{}': {error}", path.display()))?;
    if !roots
        .iter()
        .any(|root| crate::file_ops::is_within(root, &canonical))
    {
        return Err(format!(
            "refusing to write outside the music folders: {}",
            path.display()
        ));
    }
    Ok(canonical)
}

/// True when any tag of the file already carries a picture.
fn has_any_picture(path: &Path) -> Result<bool, String> {
    let file = lofty::read_from_path(path).map_err(|e| format!("reading tags: {e}"))?;
    Ok(file.tags().iter().any(|tag| !tag.pictures().is_empty()))
}

/// Hidden sibling of `path` used as the write target.
///
/// The extension is kept on purpose: lofty probes by extension, so a copy
/// named `song.mp3.partial` would not be recognised as audio.
fn temp_sibling(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = match path.extension().and_then(|s| s.to_str()) {
        Some(ext) => format!(".{stem}.gmusic-{}-{seq}.{ext}", std::process::id()),
        None => format!(".{stem}.gmusic-{}-{seq}", std::process::id()),
    };
    dir.join(name)
}

/// Rewrite `path` through a temporary copy in the same folder.
///
/// SAFETY CONTRACT — a user file is never written in place:
///
/// 1. the original is copied to a hidden sibling in the **same directory**, so
///    the final `rename(2)` stays inside one filesystem (a cross-device rename
///    would degrade to copy+unlink and lose the atomicity),
/// 2. every modification happens on the copy,
/// 3. the copy is flushed, then `rename(2)`d over the original in one atomic
///    step, then the folder itself is flushed so the new name is durable.
///
/// Any failure before the rename — unreadable source, a tag lofty refuses to
/// write, a failed flush — removes the copy and leaves the original
/// byte-identical. A crash mid-way leaves either the old file or the new one,
/// never a half-written one.
///
/// Two limitations are accepted on purpose:
///
/// - the rename replaces the **inode**, so a hard link to the same file keeps
///   the old content: it still points at the inode we swapped out,
/// - extended attributes and POSIX ACLs are not carried over: `fs::copy` only
///   reproduces the bytes and the permission bits.
fn rewrite_via_temp(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("reading '{}': {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file", path.display()));
    }
    let copy = temp_sibling(path);
    let result = (|| {
        // `fs::copy` clones the bytes and the permission bits of the original.
        std::fs::copy(path, &copy).map_err(|e| format!("copying '{}': {e}", path.display()))?;
        write(&copy)?;
        let file = std::fs::File::open(&copy)
            .map_err(|e| format!("reading '{}': {e}", copy.display()))?;
        file.sync_all()
            .map_err(|e| format!("flushing '{}': {e}", copy.display()))?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&copy);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&copy, path) {
        let _ = std::fs::remove_file(&copy);
        return Err(format!("replacing '{}': {error}", path.display()));
    }
    // Durability: `rename(2)` is atomic, but the new name lives in the parent
    // folder's own blocks. Flushing only the file can still let a power loss
    // resurrect the old file, which would make the atomic replacement atomic
    // *and* lost. So the folder is flushed too, and a folder that cannot be
    // flushed is reported instead of being ignored.
    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::File::open(dir)
        .and_then(|folder| folder.sync_all())
        .map_err(|error| format!("flushing '{}': {error}", dir.display()))?;
    Ok(())
}

/// Embed `image` as the front cover of one file.
///
/// `roots` are the configured music folders: the path is resolved through any
/// symlink it may be ([`resolve_cover_target`]) and refused unless the real
/// file lives inside one of them. Every other tag and the audio stream are
/// left alone (the picture is added to the tag that is already there, or to a
/// fresh primary tag when the file has none). A file that already carries
/// artwork is reported as [`CoverWrite::Skipped`] and is not rewritten at all.
pub fn embed_cover(path: &Path, image: &[u8], roots: &[PathBuf]) -> Result<CoverWrite, String> {
    let mime = validate_cover(image)?;
    let target = resolve_cover_target(path, roots)?;
    write_cover(&target, image, &mime)
}

/// Embed `image` as the front cover, **replacing** whatever picture was there.
///
/// This is the tag dialog's Artwork tab asking for "this is the cover now":
/// unlike [`embed_cover`], an existing picture is not a reason to skip, and the
/// tag is left with exactly one front cover. Same path safety and same atomic
/// rewrite as every other write here.
pub fn replace_cover(path: &Path, image: &[u8], roots: &[PathBuf]) -> Result<CoverWrite, String> {
    let mime = validate_cover(image)?;
    let target = resolve_cover_target(path, roots)?;
    let data = image.to_vec();
    rewrite_via_temp(&target, move |copy| put_picture(copy, &mime, &data, true))?;
    Ok(CoverWrite::Written)
}

/// Remove every embedded picture from one file.
///
/// A file that carried no picture is [`CoverWrite::Skipped`] and is not
/// rewritten, so asking to remove artwork that was never there never touches a
/// byte. Every tag of the file is cleared, not only the primary one: a leftover
/// picture in a secondary tag would still be displayed by anything that reads
/// that tag.
pub fn remove_cover(path: &Path, roots: &[PathBuf]) -> Result<CoverWrite, String> {
    let target = resolve_cover_target(path, roots)?;
    if !has_any_picture(&target)? {
        return Ok(CoverWrite::Skipped);
    }
    rewrite_via_temp(&target, |copy| {
        let mut file = lofty::read_from_path(copy).map_err(|e| format!("reading tags: {e}"))?;
        clear_pictures(&mut file);
        file.save_to_path(copy, lofty::config::WriteOptions::default())
            .map_err(|e| format!("saving tags: {e}"))?;
        // Honesty, same as the write path: confirm the removal landed before
        // the rename, so a silent lofty no-op can never be reported as removed.
        if has_any_picture(copy)? {
            return Err("the picture was not removed".into());
        }
        Ok(())
    })?;
    Ok(CoverWrite::Written)
}

/// Drop every picture from every tag of `file`, primary or not.
///
/// One rule, two actions: "remove" means no picture at all, and "replace" means
/// exactly one — the one pushed afterwards. A picture left in a secondary tag
/// would still be displayed by anything that reads that tag, so both clear the
/// whole file instead of the primary tag (what "one cover" used to mean only
/// for the primary tag). The fill-the-gap path never gets here.
fn clear_pictures(file: &mut lofty::file::TaggedFile) {
    // lofty 0.22 has no mutable iterator over the tags: collect the types
    // first, then take each one mutably.
    let types: Vec<lofty::tag::TagType> = file.tags().iter().map(|tag| tag.tag_type()).collect();
    for tag_type in types {
        if let Some(tag) = file.tag_mut(tag_type) {
            while !tag.pictures().is_empty() {
                tag.remove_picture(0);
            }
        }
    }
}

/// Write the picture into an already resolved, already checked file.
fn write_cover(path: &Path, image: &[u8], mime: &MimeType) -> Result<CoverWrite, String> {
    // Idempotence: a file that already has artwork is never rewritten.
    if has_any_picture(path)? {
        return Ok(CoverWrite::Skipped);
    }
    let mime = mime.clone();
    let data = image.to_vec();
    rewrite_via_temp(path, move |copy| put_picture(copy, &mime, &data, false))?;
    Ok(CoverWrite::Written)
}

/// Put one front cover into the copy, optionally clearing what was there.
///
/// Shared by both write paths so the skip rule and the replace rule differ in
/// exactly one place, and so the "it really landed" check cannot be forgotten
/// in one of them.
fn put_picture(copy: &Path, mime: &MimeType, data: &[u8], replace: bool) -> Result<(), String> {
    let mut file = lofty::read_from_path(copy).map_err(|e| format!("reading tags: {e}"))?;
    if file.primary_tag().is_none() && file.first_tag().is_none() {
        file.insert_tag(lofty::tag::Tag::new(file.primary_tag_type()));
    }
    if replace {
        // Every tag, not only the primary one: "this is the cover now" means one
        // cover in the file, and `remove_cover` already clears them all.
        clear_pictures(&mut file);
    }
    let tag = if let Some(tag) = file.primary_tag_mut() {
        tag
    } else if let Some(tag) = file.first_tag_mut() {
        tag
    } else {
        return Err("no writable tag".into());
    };
    tag.push_picture(Picture::new_unchecked(
        PictureType::CoverFront,
        Some(mime.clone()),
        None,
        data.to_vec(),
    ));
    file.save_to_path(copy, lofty::config::WriteOptions::default())
        .map_err(|e| format!("saving tags: {e}"))?;
    // Honesty: confirm the picture landed before the rename, so a silent lofty
    // no-op can never be reported as written.
    if !has_any_picture(copy)? {
        return Err("the picture was not saved".into());
    }
    Ok(())
}

/// Embed the same cover into every track of an album.
///
/// A thin alias of [`embed_covers`] with `replace = false`: the album panel's
/// "write the artwork into the files" action fills what is missing and never
/// overwrites a cover the user already has.
pub fn embed_album_cover(
    paths: &[String],
    image: &[u8],
    roots: &[PathBuf],
) -> Result<CoverWriteSummary, String> {
    embed_covers(paths, image, roots, false)
}

/// Write one cover into one file or into every file of an album.
///
/// Path safety comes first and is all-or-nothing: **every** path is resolved
/// through its symlinks and must land inside one of `roots` (checked with
/// [`crate::file_ops::is_within`]) before anything is read or written, so a
/// single bad entry cannot leave the album half written. A missing path is
/// reported as not found, an escape as an escape. Per-file write failures are
/// collected instead of aborting the album.
///
/// `replace` is the difference between the two callers: `false` fills what is
/// missing (an existing picture counts as [`CoverWrite::Skipped`]), `true` makes
/// the given image the cover.
pub fn embed_covers(
    paths: &[String],
    image: &[u8],
    roots: &[PathBuf],
    replace: bool,
) -> Result<CoverWriteSummary, String> {
    // A payload that is not a real image refuses the whole batch before any
    // path is touched; `embed_cover` re-validates it per file.
    validate_cover(image)?;
    check_targets(paths, roots)?;

    let mut summary = CoverWriteSummary::default();
    for path in paths {
        let outcome = if replace {
            replace_cover(Path::new(path), image, roots)
        } else {
            embed_cover(Path::new(path), image, roots)
        };
        match outcome {
            Ok(CoverWrite::Written) => summary.written += 1,
            Ok(CoverWrite::Skipped) => summary.skipped += 1,
            Err(error) => summary.failed.push(format!("{path}: {error}")),
        }
    }
    Ok(summary)
}

/// Remove the embedded picture from one file or from every file of an album.
///
/// Same all-or-nothing path check as [`embed_covers`]: one path outside the
/// music folders refuses the batch. Files that carried no artwork are counted
/// as skipped, never as removed.
pub fn remove_covers(paths: &[String], roots: &[PathBuf]) -> Result<CoverWriteSummary, String> {
    check_targets(paths, roots)?;
    let mut summary = CoverWriteSummary::default();
    for path in paths {
        match remove_cover(Path::new(path), roots) {
            Ok(CoverWrite::Written) => summary.written += 1,
            Ok(CoverWrite::Skipped) => summary.skipped += 1,
            Err(error) => summary.failed.push(format!("{path}: {error}")),
        }
    }
    Ok(summary)
}

/// Every path must exist and resolve inside a music folder, before any write.
fn check_targets(paths: &[String], roots: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("no tracks were selected".into());
    }
    if roots.is_empty() {
        return Err("no music folders are configured".into());
    }
    let mut problems: Vec<String> = Vec::new();
    for path in paths {
        if let Err(problem) = resolve_cover_target(Path::new(path), roots) {
            problems.push(problem);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Read an image file the user picked and answer it as a data URI.
///
/// The dialog picks a *file*, not bytes: this is what turns it into the payload
/// the cover commands already understand. The type is sniffed from the bytes
/// (PNG, JPEG or GIF, up to [`MAX_IMAGE_BYTES`]) and never taken from the file
/// name, so a `.jpg` that is really a PNG is stored as what it is. Nothing is
/// written anywhere: this is a read.
pub fn cover_data_uri(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading '{}': {e}", path.display()))?;
    let mime = validate_cover(&bytes)?;
    let declared = match mime {
        MimeType::Png => "image/png",
        MimeType::Jpeg => "image/jpeg",
        _ => "image/gif",
    };
    Ok(format!(
        "data:{declared};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

/// Decode the image payload the frontend sends: the data URI the existing
/// cover lookup (`download_cover`) answers, or its raw base64 body.
pub fn decode_cover_image(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("the cover image is empty".into());
    }
    let payload = match trimmed.strip_prefix("data:") {
        Some(rest) => {
            let (header, body) = rest
                .split_once(',')
                .ok_or_else(|| "the data URI has no payload".to_string())?;
            if !header.contains(";base64") {
                return Err(format!("unsupported cover encoding: {header}"));
            }
            body
        }
        None => trimmed,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| format!("the cover image is not valid base64: {e}"))?;
    if bytes.is_empty() {
        return Err("the cover image is empty".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!("the cover image is larger than {MAX_IMAGE_BYTES} bytes"));
    }
    // Sniff before returning: nothing but a real PNG, JPEG or GIF is a cover,
    // whatever type the data URI claims.
    image_mime(&bytes)?;
    Ok(bytes)
}

/// Bulk edit: apply the same patch to many files, collecting failures.
/// Returns (updated_count, errors) — one bad file must not abort the rest.
pub fn edit_many(paths: &[String], patch: TagPatch) -> (usize, Vec<String>) {
    if patch.is_empty() {
        return (0, vec!["no tag fields provided".into()]);
    }
    let mut updated = 0usize;
    let mut errors = Vec::new();
    for path in paths {
        // Rebuild the patch per file (TagPatch is not Clone).
        let single = TagPatch {
            title: patch.title.clone(),
            artist: patch.artist.clone(),
            album: patch.album.clone(),
            genre: patch.genre.clone(),
            album_artist: patch.album_artist.clone(),
            year: patch.year,
            track: patch.track,
            disc: patch.disc,
            track_total: patch.track_total,
            disc_total: patch.disc_total,
            publisher: patch.publisher.clone(),
            composer: patch.composer.clone(),
            conductor: patch.conductor.clone(),
            comments: patch.comments.clone(),
            grouping: patch.grouping.clone(),
            title_sort: patch.title_sort.clone(),
            artist_sort: patch.artist_sort.clone(),
            album_sort: patch.album_sort.clone(),
            clear: patch.clear.clone(),
            custom: patch.custom.clone(),
            custom_remove: patch.custom_remove.clone(),
        };
        match edit_tags(Path::new(path), single) {
            Ok(()) => updated += 1,
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    (updated, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::picture::{MimeType, PictureType};

    #[allow(dead_code)]
    fn tiny_mp3() -> Vec<u8> {
        // Minimal MPEG frame (valid sync + silence) — enough for lofty to
        // attach an ID3v2 tag to.
        // MPEG-1 layer 3 silence: 0xFF 0xFB 0x90 0x00 + padding zeros
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.extend(std::iter::repeat_n(0u8, 400));
        frame
    }

    #[test]
    fn bulk_edit_updates_all_and_collects_errors() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp3");
        let b = dir.path().join("b.mp3");
        for path in [&a, &b] {
            std::fs::copy(
                format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
                path,
            )
            .unwrap();
        }
        let paths = vec![
            a.to_string_lossy().to_string(),
            b.to_string_lossy().to_string(),
            "/definitely/missing/file.mp3".into(),
        ];
        let (updated, errors) = edit_many(&paths, TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: Some("Soundtrack".into()),
            album_artist: None,
            year: Some(2024),
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        });
        assert_eq!(updated, 2, "both real files must be updated");
        assert_eq!(errors.len(), 1, "missing file reported, not fatal");
        let file = lofty::read_from_path(&a).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag()).unwrap();
        assert_eq!(tag.genre().map(|g| g.trim().to_owned()), Some("Soundtrack".to_owned()));
        assert_eq!(tag.year(), Some(2024));
        drop(dir);
    }

    // ---- cover embedding (album artwork written into the files) ----

    /// JPEG payload: only the magic bytes and the round trip matter here.
    fn jpeg() -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    fn png() -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    fn gif() -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    /// A real WebP header: recognised by its `RIFF....WEBP` magic, rejected by
    /// the three types a tag may honestly carry.
    fn webp() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&[0x1A, 0, 0, 0]);
        bytes.extend_from_slice(b"WEBPVP8 ");
        bytes.extend_from_slice(b"g-music cover payload");
        bytes
    }

    /// True when `path` is itself a symlink (not its target).
    fn is_symlink(path: &Path) -> bool {
        std::fs::symlink_metadata(path)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
    }

    /// Permission bits of `path`, for the "the rewrite keeps the mode" pin.
    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Every item of the file's primary tag as `key=value`, sorted: a cover
    /// write must not drop any of them, not only the well-known fields.
    fn all_tag_items(path: &Path) -> Vec<String> {
        let file = lofty::read_from_path(path).unwrap();
        let tag = file
            .primary_tag()
            .or_else(|| file.first_tag())
            .expect("tag");
        let mut items: Vec<String> = tag
            .items()
            .map(|item| format!("{:?}={:?}", item.key(), item.value()))
            .collect();
        items.sort();
        items
    }

    /// A tiny PCM WAV: lofty reads the stream, but it is the format whose tag
    /// support is the weakest, so the cover write must be honest about it.
    fn wav_bytes() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&36u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&[128u8, 129, 130, 131, 132, 133, 134, 135]);
        bytes
    }

    /// Copy of a committed fixture inside `dir` — the fixtures are never touched.
    fn fixture_copy(dir: &Path, fixture: &str, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::copy(
            format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();
        path
    }

    fn tagged_patch() -> TagPatch {
        TagPatch {
            title: Some("Punchline".into()),
            artist: Some("Ai Higuchi".into()),
            album: Some("Attack on Titan".into()),
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        }
    }

    /// File names present in `dir` (the temp copy must never survive).
    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn picture_of(path: &Path) -> Option<lofty::picture::Picture> {
        let file = lofty::read_from_path(path).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag())?;
        tag.pictures().first().cloned()
    }

    #[test]
    fn embed_cover_writes_the_front_picture_and_keeps_the_other_tags() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        edit_tags(&path, tagged_patch()).expect("tags first");
        let duration = lofty::read_from_path(&path).unwrap().properties().duration();

        let outcome = embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()])
            .expect("the cover must be written");
        assert_eq!(outcome, CoverWrite::Written);

        let file = lofty::read_from_path(&path).unwrap();
        let tag = file
            .primary_tag()
            .or_else(|| file.first_tag())
            .expect("tag survives");
        // Every other tag survives the rewrite.
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".into()));
        assert_eq!(tag.artist().map(|t| t.trim().to_owned()), Some("Ai Higuchi".into()));
        assert_eq!(tag.album().map(|t| t.trim().to_owned()), Some("Attack on Titan".into()));
        // The picture is the front cover, typed from its bytes.
        let picture = tag.pictures().first().expect("picture");
        assert_eq!(picture.pic_type(), PictureType::CoverFront);
        assert_eq!(picture.mime_type(), Some(&MimeType::Jpeg));
        assert_eq!(picture.data(), jpeg().as_slice());
        // The audio stream is untouched.
        assert_eq!(file.properties().duration(), duration);
        // And no temporary file survived the rewrite.
        assert_eq!(entries(dir.path()), vec!["song.mp3".to_string()]);
    }

    #[test]
    fn embed_cover_works_on_flac_and_types_the_picture_from_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        let duration = lofty::read_from_path(&path).unwrap().properties().duration();

        assert_eq!(
            embed_cover(&path, &png(), &[dir.path().to_path_buf()]).unwrap(),
            CoverWrite::Written
        );

        let file = lofty::read_from_path(&path).unwrap();
        assert_eq!(file.properties().duration(), duration, "audio stream untouched");
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag");
        let picture = tag.pictures().first().expect("picture");
        assert_eq!(picture.pic_type(), PictureType::CoverFront);
        assert_eq!(picture.mime_type(), Some(&MimeType::Png));
        assert_eq!(picture.data(), png().as_slice());
        assert_eq!(entries(dir.path()), vec!["song.flac".to_string()]);
    }

    #[test]
    fn embed_cover_skips_a_file_that_already_has_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        assert_eq!(
            embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()]).unwrap(),
            CoverWrite::Written
        );
        let written_bytes = std::fs::read(&path).unwrap();

        // Idempotent and honest: skipped, never silently rewritten.
        assert_eq!(
            embed_cover(&path, &png(), &[dir.path().to_path_buf()]).unwrap(),
            CoverWrite::Skipped
        );
        assert_eq!(std::fs::read(&path).unwrap(), written_bytes);
        assert_eq!(picture_of(&path).map(|p| p.data().to_vec()), Some(jpeg()));
    }

    #[test]
    fn replace_cover_swaps_the_picture_and_leaves_exactly_one_cover() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        edit_tags(&path, tagged_patch()).expect("tags first");
        let roots = [dir.path().to_path_buf()];
        assert_eq!(embed_cover(&path, &jpeg(), &roots).unwrap(), CoverWrite::Written);
        let duration = lofty::read_from_path(&path).unwrap().properties().duration();

        // The user says "this is the cover now": the old picture must go, not
        // be skipped like the fill-the-gap path does.
        assert_eq!(replace_cover(&path, &png(), &roots).unwrap(), CoverWrite::Written);

        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag");
        assert_eq!(tag.pictures().len(), 1, "one cover, not two");
        let picture = tag.pictures().first().expect("picture");
        assert_eq!(picture.pic_type(), PictureType::CoverFront);
        assert_eq!(picture.mime_type(), Some(&MimeType::Png));
        assert_eq!(picture.data(), png().as_slice());
        // The rest of the tag and the audio stream survive the rewrite.
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".into()));
        assert_eq!(file.properties().duration(), duration);
        assert_eq!(entries(dir.path()), vec!["song.mp3".to_string()]);
    }

    /// "Exactly one cover" is a fact about the file, not about its primary tag:
    /// a picture left in a secondary tag is still displayed by anything that
    /// reads that tag. The rule lives in one function because "remove" and
    /// "replace" share it, and it is pinned here because lofty 0.22 can *read*
    /// a file with two picture tags (an APE tag on an MP3) but not write one,
    /// so the fixture is built in memory.
    #[test]
    fn clearing_pictures_empties_every_tag_not_only_the_primary_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        assert_eq!(
            embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()]).unwrap(),
            CoverWrite::Written
        );
        let mut file = lofty::read_from_path(&path).unwrap();
        let mut secondary = lofty::tag::Tag::new(lofty::tag::TagType::Ape);
        secondary.push_picture(Picture::new_unchecked(
            PictureType::CoverFront,
            Some(MimeType::Jpeg),
            None,
            jpeg(),
        ));
        file.insert_tag(secondary);
        assert_eq!(
            file.tags().iter().map(|tag| tag.pictures().len()).sum::<usize>(),
            2,
            "one picture in each tag before clearing"
        );

        clear_pictures(&mut file);

        assert!(
            file.tags().iter().all(|tag| tag.pictures().is_empty()),
            "no tag keeps a picture"
        );
        assert_eq!(file.tags().len(), 2, "the tags themselves stay");
    }

    #[test]
    fn remove_cover_clears_the_picture_and_keeps_the_other_tags() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        edit_tags(&path, tagged_patch()).expect("tags first");
        let roots = [dir.path().to_path_buf()];
        assert_eq!(embed_cover(&path, &jpeg(), &roots).unwrap(), CoverWrite::Written);
        let duration = lofty::read_from_path(&path).unwrap().properties().duration();

        assert_eq!(remove_cover(&path, &roots).unwrap(), CoverWrite::Written);

        let file = lofty::read_from_path(&path).unwrap();
        assert!(
            file.tags().iter().all(|tag| tag.pictures().is_empty()),
            "no tag keeps a picture"
        );
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag");
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".into()));
        assert_eq!(file.properties().duration(), duration);
        assert_eq!(entries(dir.path()), vec!["song.flac".to_string()]);
    }

    #[test]
    fn remove_cover_reports_skipped_when_there_was_no_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        let untouched = std::fs::read(&path).unwrap();

        assert_eq!(
            remove_cover(&path, &[dir.path().to_path_buf()]).unwrap(),
            CoverWrite::Skipped
        );
        assert_eq!(std::fs::read(&path).unwrap(), untouched, "nothing to remove, nothing written");
    }

    #[test]
    fn cover_operations_refuse_a_path_outside_the_music_folders() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let roots = [dir.path().to_path_buf()];
        let path = fixture_copy(outside.path(), "sine.mp3", "song.mp3");

        let error = replace_cover(&path, &jpeg(), &roots).unwrap_err();
        assert!(error.contains("outside the music folders"), "{error}");
        let error = remove_cover(&path, &roots).unwrap_err();
        assert!(error.contains("outside the music folders"), "{error}");
    }

    #[test]
    fn remove_covers_summarises_one_file_or_a_whole_album() {
        let dir = tempfile::tempdir().unwrap();
        let roots = [dir.path().to_path_buf()];
        let a = fixture_copy(dir.path(), "sine.mp3", "a.mp3");
        let b = fixture_copy(dir.path(), "sine.flac", "b.flac");
        embed_cover(&a, &jpeg(), &roots).unwrap();

        let paths = vec![a.display().to_string(), b.display().to_string()];
        let summary = remove_covers(&paths, &roots).unwrap();
        assert_eq!(summary.written, 1, "only the file that had artwork");
        assert_eq!(summary.skipped, 1, "the clean one is not rewritten");
        assert!(summary.failed.is_empty());
    }

    #[test]
    fn cover_data_uri_types_a_picked_file_from_its_own_bytes() {
        let dir = tempfile::tempdir().unwrap();
        // A file named .jpg that really holds PNG bytes: the name must not win.
        let path = dir.path().join("cover.jpg");
        std::fs::write(&path, png()).unwrap();

        let uri = cover_data_uri(&path).unwrap();
        assert!(uri.starts_with("data:image/png;base64,"), "{uri}");

        // And a file that is not an image is refused instead of being embedded.
        let text = dir.path().join("notes.jpg");
        std::fs::write(&text, b"not an image").unwrap();
        assert!(cover_data_uri(&text).is_err());
    }

    #[test]
    fn a_failed_write_leaves_the_original_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.mp3");
        let original = b"this is not an audio file".to_vec();
        std::fs::write(&path, &original).unwrap();

        let error = embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()])
            .expect_err("a non-audio file must fail");
        assert!(error.contains("reading"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(entries(dir.path()), vec!["broken.mp3".to_string()]);
    }

    #[test]
    fn the_temporary_copy_is_discarded_when_the_rewrite_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        let original = std::fs::read(&path).unwrap();

        // The safety contract, exercised at the seam: the original is only
        // replaced after the copy is fully written, so a failure inside the
        // rewrite leaves it untouched and takes the copy with it.
        let error = rewrite_via_temp(&path, |_copy| Err("boom".into())).unwrap_err();
        assert_eq!(error, "boom");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(entries(dir.path()), vec!["song.mp3".to_string()]);
    }

    #[test]
    fn album_write_reports_written_skipped_and_failed_per_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = fixture_copy(dir.path(), "sine.mp3", "01 - first.mp3");
        let second = fixture_copy(dir.path(), "sine.flac", "02 - second.flac");
        let already = fixture_copy(dir.path(), "sine.mp3", "03 - already.mp3");
        embed_cover(&already, &jpeg(), &[dir.path().to_path_buf()]).unwrap();
        let broken = dir.path().join("04 - broken.mp3");
        std::fs::write(&broken, b"nope").unwrap();

        let paths: Vec<String> = [&first, &second, &already, &broken]
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let summary = embed_album_cover(&paths, &jpeg(), &[dir.path().to_path_buf()]).unwrap();

        assert_eq!(summary.written, 2, "{summary:?}");
        assert_eq!(summary.skipped, 1, "{summary:?}");
        assert_eq!(summary.failed.len(), 1, "{summary:?}");
        assert!(summary.failed[0].contains("04 - broken.mp3"), "{summary:?}");
        // Written really means written.
        assert_eq!(picture_of(&first).map(|p| p.data().to_vec()), Some(jpeg()));
        assert_eq!(picture_of(&second).map(|p| p.data().to_vec()), Some(jpeg()));
    }

    #[test]
    fn album_write_refuses_a_path_outside_the_music_folders() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let path = fixture_copy(outside.path(), "sine.mp3", "outside.mp3");
        let original = std::fs::read(&path).unwrap();
        let paths = vec![path.to_string_lossy().into_owned()];

        let error = embed_album_cover(&paths, &jpeg(), &[root.path().to_path_buf()])
            .expect_err("outside the library must be refused");
        assert!(error.contains("outside the music folders"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(picture_of(&path).is_none());
    }

    #[test]
    fn album_write_needs_at_least_one_root_and_one_path() {
        let root = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        let paths = vec![path.to_string_lossy().into_owned()];

        let error = embed_album_cover(&paths, &jpeg(), &[]).expect_err("no music folders");
        assert!(error.contains("no music folders"), "{error}");
        let error = embed_album_cover(&[], &jpeg(), &[dir.path().to_path_buf()])
            .expect_err("no paths");
        assert!(error.contains("no tracks"), "{error}");
        let error = embed_album_cover(&paths, &[], &[dir.path().to_path_buf()])
            .expect_err("empty image");
        assert!(error.contains("empty"), "{error}");
        assert!(root.path().exists());
    }

    #[test]
    fn a_missing_path_is_reported_as_not_found_not_as_an_escape() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone.mp3");
        let paths = vec![missing.to_string_lossy().into_owned()];

        let error = embed_album_cover(&paths, &jpeg(), &[dir.path().to_path_buf()])
            .expect_err("a missing file must be refused");
        assert!(error.contains("not found"), "{error}");
        assert!(
            !error.contains("outside the music folders"),
            "a missing path is not an escape: {error}"
        );

        // A link whose target is gone is a "not found" too, never an escape.
        let dangling = dir.path().join("dangling.mp3");
        std::os::unix::fs::symlink(dir.path().join("nowhere.mp3"), &dangling).unwrap();
        let error = embed_cover(&dangling, &jpeg(), &[dir.path().to_path_buf()])
            .expect_err("a dangling link must be refused");
        assert!(error.contains("not found"), "{error}");
        assert!(is_symlink(&dangling), "the dangling link is left alone");
    }

    #[test]
    fn cover_payload_must_really_be_png_jpeg_or_gif() {
        use base64::Engine;
        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);

        // The three types a tag can honestly carry are accepted.
        for bytes in [jpeg(), png(), gif()] {
            assert_eq!(decode_cover_image(&encode(&bytes)).unwrap(), bytes);
        }
        // The declared media type is never trusted over the bytes.
        let error = decode_cover_image(&format!("data:text/plain;base64,{}", encode(b"just text")))
            .expect_err("a text payload is not a cover");
        assert!(error.contains("not a PNG, JPEG or GIF"), "{error}");
        let error = decode_cover_image(&format!("data:image/webp;base64,{}", encode(&webp())))
            .expect_err("webp is not a type the tag can carry");
        assert!(error.contains("not a PNG, JPEG or GIF"), "{error}");
        // A data URI that lies about its bytes is refused too.
        let error = decode_cover_image(&format!("data:image/png;base64,{}", encode(&webp())))
            .expect_err("the bytes win over the declared type");
        assert!(error.contains("not a PNG, JPEG or GIF"), "{error}");
        // An empty payload stays empty, whatever it claims to be.
        let error = decode_cover_image("data:image/png;base64,").expect_err("empty payload");
        assert!(error.contains("empty"), "{error}");
    }

    #[test]
    fn a_symlinked_track_is_written_through_and_stays_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let real_dir = dir.path().join("real");
        std::fs::create_dir(&real_dir).unwrap();
        let real = fixture_copy(&real_dir, "sine.mp3", "song.mp3");
        let link = dir.path().join("song.mp3");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let outcome = embed_cover(&link, &jpeg(), &[dir.path().to_path_buf()])
            .expect("the link must be followed");
        assert_eq!(outcome, CoverWrite::Written);
        assert!(is_symlink(&link), "the link must stay a link, not become a copy");
        assert_eq!(
            picture_of(&real).map(|p| p.data().to_vec()),
            Some(jpeg()),
            "the artwork must land in the file the link points at"
        );
        assert!(picture_of(&link).is_some(), "reading through the link sees it");
    }

    #[test]
    fn an_album_write_follows_a_symlinked_track_and_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let real_dir = dir.path().join("real");
        std::fs::create_dir(&real_dir).unwrap();
        let real = fixture_copy(&real_dir, "sine.mp3", "song.mp3");
        let link = dir.path().join("song.mp3");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let paths = vec![link.to_string_lossy().into_owned()];

        let summary = embed_album_cover(&paths, &jpeg(), &[dir.path().to_path_buf()]).unwrap();
        assert_eq!(summary, CoverWriteSummary { written: 1, skipped: 0, failed: vec![] });
        assert!(is_symlink(&link), "the link must stay a link");
        assert_eq!(picture_of(&real).map(|p| p.data().to_vec()), Some(jpeg()));
        // The temporary copy lives next to the real file, never next to the link.
        assert_eq!(entries(dir.path()), vec!["real".to_string(), "song.mp3".to_string()]);
        assert_eq!(entries(&real_dir), vec!["song.mp3".to_string()]);
    }

    #[test]
    fn a_symlink_pointing_outside_the_music_folders_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let real = fixture_copy(outside.path(), "sine.mp3", "real.mp3");
        let link = root.path().join("song.mp3");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let original = std::fs::read(&real).unwrap();

        let error = embed_cover(&link, &jpeg(), &[root.path().to_path_buf()])
            .expect_err("a link escaping the library must be refused");
        assert!(error.contains("outside the music folders"), "{error}");
        assert!(is_symlink(&link), "the link is left alone");
        assert_eq!(std::fs::read(&real).unwrap(), original, "the target is untouched");
    }

    #[test]
    fn every_path_is_checked_before_the_first_write() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let good = fixture_copy(root.path(), "sine.mp3", "good.mp3");
        let original = std::fs::read(&good).unwrap();
        let escape = fixture_copy(outside.path(), "sine.mp3", "escape.mp3");

        // The bad entry comes last: safety is still all-or-nothing.
        let paths = vec![
            good.to_string_lossy().into_owned(),
            escape.to_string_lossy().into_owned(),
        ];
        let error = embed_album_cover(&paths, &jpeg(), &[root.path().to_path_buf()])
            .expect_err("one escape refuses the album");
        assert!(error.contains("outside the music folders"), "{error}");
        assert!(error.contains("escape.mp3"), "{error}");
        assert_eq!(std::fs::read(&good).unwrap(), original, "nothing was written");
        assert!(picture_of(&good).is_none());
        assert!(picture_of(&escape).is_none());
        assert_eq!(entries(root.path()), vec!["good.mp3".to_string()]);
    }

    #[test]
    fn album_write_refuses_a_parent_dir_escape_and_a_prefix_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("music");
        std::fs::create_dir(&root).unwrap();
        // Sits next to the root and only shares its name as a string prefix:
        // `music-evil` must never be treated as inside `music`.
        let sibling = dir.path().join("music-evil");
        std::fs::create_dir(&sibling).unwrap();
        let sibling_track = fixture_copy(&sibling, "sine.mp3", "song.mp3");
        let up = dir.path().join("up.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &up,
        )
        .unwrap();

        for escaped in [sibling_track.clone(), root.join("..").join("up.mp3")] {
            let paths = vec![escaped.to_string_lossy().into_owned()];
            let error = embed_album_cover(&paths, &jpeg(), std::slice::from_ref(&root))
                .expect_err("outside the root must be refused");
            assert!(error.contains("outside the music folders"), "{error}");
        }
        assert!(picture_of(&sibling_track).is_none());
        assert!(picture_of(&up).is_none());
    }

    #[test]
    fn album_write_keeps_going_after_a_file_fails() {
        let dir = tempfile::tempdir().unwrap();
        let first = fixture_copy(dir.path(), "sine.mp3", "01 - first.mp3");
        let broken = dir.path().join("02 - broken.mp3");
        std::fs::write(&broken, b"not audio").unwrap();
        let last = fixture_copy(dir.path(), "sine.flac", "03 - last.flac");
        let broken_bytes = std::fs::read(&broken).unwrap();

        let paths: Vec<String> = [&first, &broken, &last]
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let summary = embed_album_cover(&paths, &jpeg(), &[dir.path().to_path_buf()]).unwrap();

        assert_eq!(summary.written, 2, "the neighbours are still written: {summary:?}");
        assert_eq!(summary.skipped, 0, "{summary:?}");
        assert_eq!(summary.failed.len(), 1, "{summary:?}");
        assert!(summary.failed[0].contains("02 - broken.mp3"), "{summary:?}");
        assert_eq!(std::fs::read(&broken).unwrap(), broken_bytes, "the failure is not destructive");
        assert_eq!(picture_of(&first).map(|p| p.data().to_vec()), Some(jpeg()));
        assert_eq!(picture_of(&last).map(|p| p.data().to_vec()), Some(jpeg()));
        assert_eq!(entries(dir.path()).len(), 3, "no temp copy survived: {:?}", entries(dir.path()));
    }

    #[test]
    fn an_unwritable_folder_fails_per_file_without_touching_the_track() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        let path = fixture_copy(&locked, "sine.mp3", "song.mp3");
        let original = std::fs::read(&path).unwrap();
        let neighbour = fixture_copy(dir.path(), "sine.mp3", "neighbour.mp3");

        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Running as root ignores the mode bits: then there is nothing to prove.
        let enforced = std::fs::write(locked.join(".probe"), b"x").is_err();
        let paths = vec![
            path.to_string_lossy().into_owned(),
            neighbour.to_string_lossy().into_owned(),
        ];
        let summary = embed_album_cover(&paths, &jpeg(), &[dir.path().to_path_buf()]);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !enforced {
            return;
        }

        let summary = summary.expect("a locked folder is a per-file failure");
        assert_eq!(summary.failed.len(), 1, "{summary:?}");
        assert!(summary.failed[0].contains("song.mp3"), "{summary:?}");
        assert_eq!(summary.written, 1, "the album keeps going: {summary:?}");
        assert_eq!(std::fs::read(&path).unwrap(), original, "the track is untouched");
        assert!(picture_of(&path).is_none());
        assert_eq!(picture_of(&neighbour).map(|p| p.data().to_vec()), Some(jpeg()));
    }

    #[test]
    fn tag_audio_and_mode_survive_a_cover_write_in_every_format() {
        let dir = tempfile::tempdir().unwrap();
        for fixture in [
            "sine.mp3",
            "sine.flac",
            "sine.ogg",
            "sine.m4a",
            "sine.aiff",
            "sine.opus",
        ] {
            let path = fixture_copy(dir.path(), fixture, fixture);
            edit_tags(&path, tagged_patch()).unwrap_or_else(|e| panic!("{fixture}: {e}"));
            let items = all_tag_items(&path);
            let duration = lofty::read_from_path(&path).unwrap().properties().duration();
            let mode = mode_of(&path);

            let outcome = embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()])
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));
            assert_eq!(outcome, CoverWrite::Written, "{fixture}");

            assert_eq!(all_tag_items(&path), items, "{fixture}: every tag item survives");
            assert_eq!(
                lofty::read_from_path(&path).unwrap().properties().duration(),
                duration,
                "{fixture}: the audio stream is untouched"
            );
            assert_eq!(mode_of(&path), mode, "{fixture}: the permission bits are kept");
            let picture = picture_of(&path).unwrap_or_else(|| panic!("{fixture}: picture"));
            // MP4's `covr` atom has no picture-type field, so lofty reads the
            // type back as `Other` there; every other container keeps it.
            let expected_type = if fixture.ends_with(".m4a") {
                PictureType::Other
            } else {
                PictureType::CoverFront
            };
            assert_eq!(picture.pic_type(), expected_type, "{fixture}");
            assert_eq!(picture.mime_type(), Some(&MimeType::Jpeg), "{fixture}");
            assert_eq!(picture.data(), jpeg().as_slice(), "{fixture}");
        }
        assert_eq!(entries(dir.path()).len(), 6, "no temp copy survived: {:?}", entries(dir.path()));
    }

    #[test]
    fn a_format_lofty_cannot_tag_is_never_reported_as_a_silent_skip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        let original = wav_bytes();
        std::fs::write(&path, &original).unwrap();

        match embed_cover(&path, &jpeg(), &[dir.path().to_path_buf()]) {
            // Either the picture really lands in the file…
            Ok(CoverWrite::Written) => assert_eq!(
                picture_of(&path).map(|p| p.data().to_vec()),
                Some(jpeg()),
                "written means present"
            ),
            // …or the format is refused and the file is byte-identical.
            Ok(CoverWrite::Skipped) => panic!("a silent skip would hide the failure"),
            Err(_) => {
                assert_eq!(std::fs::read(&path).unwrap(), original, "refused means untouched");
                assert!(picture_of(&path).is_none());
            }
        }
        assert_eq!(entries(dir.path()), vec!["song.wav".to_string()]);
    }

    #[test]
    fn cover_payload_accepts_data_uris_and_raw_base64() {
        use base64::Engine;
        let bytes = jpeg();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);

        assert_eq!(
            decode_cover_image(&format!("data:image/jpeg;base64,{encoded}")).unwrap(),
            bytes
        );
        assert_eq!(decode_cover_image(&encoded).unwrap(), bytes);
        assert!(decode_cover_image("  ").is_err());
        assert!(decode_cover_image("not base64 at all").is_err());
    }

    #[test]
    fn edit_tags_roundtrip_on_mp3() {
        // Use the committed real mp3 fixture (handcrafted MPEG frames are
        // invalid to lofty's parser).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::copy(
            format!("{}/tests/fixtures/sine.mp3", env!("CARGO_MANIFEST_DIR")),
            &path,
        )
        .unwrap();

        edit_tags(&path, TagPatch {
            title: Some("Punchline".into()),
            artist: Some("Ai Higuchi".into()),
            album: Some("Attack on Titan".into()),
            genre: Some("Anime".into()),
            album_artist: Some("Ai Higuchi".into()),
            year: Some(2022),
            track: Some(7),
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        })
        .expect("edit must succeed");

        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().or_else(|| file.first_tag()).expect("tag must exist");
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".to_owned()));
        assert_eq!(tag.artist().map(|a| a.trim().to_owned()), Some("Ai Higuchi".to_owned()));
        assert_eq!(tag.album().map(|t| t.trim().to_owned()), Some("Attack on Titan".to_owned()));
        assert_eq!(tag.genre().map(|g| g.trim().to_owned()), Some("Anime".to_owned()));
        assert_eq!(tag.year(), Some(2022));
        assert_eq!(tag.track(), Some(7));
        // dir stays alive until the end; cleanup happens on drop
        drop(dir);
    }

    // ---- clearing a fixed field (the dialog's Propiedades tab, T5b) ----

    /// A patch with every fixed field absent and no lists: the shape of the
    /// command args when the user edited one field and left the rest alone.
    fn blank_patch() -> TagPatch {
        TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom: None,
            custom_remove: None,
            clear: None,
        }
    }

    /// Write the sello, a comment and the year, so a clear has something to
    /// remove.
    fn write_clearable_fields(path: &Path) {
        let mut patch = blank_patch();
        patch.title = Some("Punchline".into());
        patch.publisher = Some("Sello Original".into());
        patch.comments = Some("Comentario".into());
        patch.year = Some(2022);
        edit_tags(path, patch).expect("the fields to clear must be written");
    }

    /// The sello, the comment and the year as the file answers them now.
    fn clearable_fields(path: &Path) -> (Option<String>, Option<String>, Option<u32>) {
        let tag = tags_of(path);
        let text = |key: ItemKey| tag.get_string(&key).map(str::to_owned);
        (
            // On ID3v2 the sello is written as `Publisher` and read back as
            // `Label` (one `TPUB` frame): accept either, the point is "gone".
            text(ItemKey::Publisher).or_else(|| text(ItemKey::Label)),
            text(ItemKey::Comment),
            tag.year(),
        )
    }

    /// A patch that only carries the clear list.
    fn clear_patch(names: &[&str]) -> TagPatch {
        let mut patch = blank_patch();
        patch.clear = Some(names.iter().map(|name| (*name).to_string()).collect());
        patch
    }

    /// A clear list is a change on its own: `edit_many` refuses a patch that
    /// would touch nothing, and clearing a tag is something.
    #[test]
    fn a_clear_list_is_not_an_empty_patch() {
        let mut patch = blank_patch();
        assert!(patch.is_empty(), "nothing is set and nothing is cleared");
        patch.clear = Some(vec!["publisher".into()]);
        assert!(!patch.is_empty(), "clearing the sello is a change");
    }

    /// Emptying a text field removes that tag — the sello and the comment —
    /// and leaves the fields nobody named alone.
    ///
    /// The sello is the reason this test checks two keys: on ID3v2 the field is
    /// written as `Publisher` and answered as `Label` (one `TPUB` frame), so a
    /// clear that removed only the write key would leave the old value in the
    /// file with nothing to show it was still there.
    #[test]
    fn clearing_a_text_field_removes_it() {
        for fixture in ["sine.mp3", "sine.flac"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            write_clearable_fields(&path);

            edit_tags(&path, clear_patch(&["publisher", "comments"]))
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            assert_eq!(tag.get_string(&ItemKey::Publisher), None, "{fixture}: sello under its write key");
            assert_eq!(tag.get_string(&ItemKey::Label), None, "{fixture}: sello under the key ID3v2 answers");
            assert_eq!(tag.get_string(&ItemKey::Comment), None, "{fixture}: comment");
            // The control: the fields the call did not name keep their values.
            assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".to_owned()), "{fixture}");
            assert_eq!(tag.year(), Some(2022), "{fixture}");
        }
    }

    /// Emptying a number removes it from every format the dialog writes, and
    /// the number pair keeps the half it was not asked to clear.
    #[test]
    fn clearing_a_numeric_field_removes_it() {
        for fixture in ["sine.mp3", "sine.flac", "sine.m4a"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            let mut written = blank_patch();
            written.year = Some(2022);
            written.track = Some(7);
            written.disc = Some(1);
            written.track_total = Some(12);
            written.disc_total = Some(2);
            edit_tags(&path, written).unwrap_or_else(|e| panic!("{fixture}: {e}"));
            assert_eq!(tags_of(&path).year(), Some(2022), "{fixture}: the year was written");

            edit_tags(&path, clear_patch(&["year", "track", "disc", "trackTotal", "discTotal"]))
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            assert_eq!(tag.year(), None, "{fixture}: year");
            assert_eq!(tag.track(), None, "{fixture}: track");
            assert_eq!(tag.disk(), None, "{fixture}: disc");
            assert_eq!(tag.track_total(), None, "{fixture}: track total");
            assert_eq!(tag.disk_total(), None, "{fixture}: disc total");

            // The pair's other half: emptying only the total keeps the number,
            // which is what the dialog sends when only "de N" is emptied.
            let mut written = blank_patch();
            written.track = Some(7);
            written.track_total = Some(12);
            edit_tags(&path, written).unwrap_or_else(|e| panic!("{fixture}: {e}"));
            edit_tags(&path, clear_patch(&["trackTotal"]))
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            assert_eq!(tag.track(), Some(7), "{fixture}: the number stays");
            assert_eq!(tag.track_total(), None, "{fixture}: only the total is gone");

            // And the reverse: emptying only the number keeps the total. ID3v2
            // has no "number unknown" other than `0` inside its `TRCK` pair
            // (lofty's `DEFAULT_NUMBER_IN_PAIR`), so an MP3 reads the number
            // back as 0; the other two formats just drop the missing half.
            let mut written = blank_patch();
            written.track = Some(7);
            written.track_total = Some(12);
            edit_tags(&path, written).unwrap_or_else(|e| panic!("{fixture}: {e}"));
            edit_tags(&path, clear_patch(&["track"]))
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            let expected = if fixture == "sine.mp3" { Some(0) } else { None };
            assert_eq!(tag.track(), expected, "{fixture}: the number");
            assert_eq!(tag.track_total(), Some(12), "{fixture}: the total stays");
        }
    }

    /// Absent means "leave alone": a patch with no clear list (the shape of a
    /// save that only changed a value) must not remove anything.
    #[test]
    fn a_patch_without_a_clear_list_leaves_every_tag_as_it_was() {
        for fixture in ["sine.mp3", "sine.flac"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            write_clearable_fields(&path);

            let mut patch = blank_patch();
            patch.title = Some("Kaikai Kitan".into());
            edit_tags(&path, patch).unwrap_or_else(|e| panic!("{fixture}: {e}"));

            assert_eq!(
                clearable_fields(&path),
                (Some("Sello Original".into()), Some("Comentario".into()), Some(2022)),
                "{fixture}: nothing was named, so nothing was cleared"
            );
            // The control: the one field that was sent really did change.
            assert_eq!(
                tags_of(&path).title().map(|t| t.trim().to_owned()),
                Some("Kaikai Kitan".to_owned()),
                "{fixture}"
            );
        }
    }

    /// An unknown name is a refusal with the file untouched — not a silent
    /// skip, and not a half-applied save when the same list also names a real
    /// field.
    #[test]
    fn an_unknown_name_in_the_clear_list_is_refused_and_the_file_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        write_clearable_fields(&path);
        let before = std::fs::read(&path).unwrap();

        let err = edit_tags(&path, clear_patch(&["label"]))
            .expect_err("an unknown field name must be refused");
        assert!(err.contains("'label'"), "{err}");
        assert!(err.contains("is not a fixed tag field"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "refused means byte-identical");

        // Every name is resolved before the first removal: a valid name in
        // front of the bad one must not be applied.
        edit_tags(&path, clear_patch(&["publisher", "label"]))
            .expect_err("the whole list is refused");
        assert_eq!(std::fs::read(&path).unwrap(), before, "no partial clear");
        assert_eq!(
            clearable_fields(&path),
            (Some("Sello Original".into()), Some("Comentario".into()), Some(2022))
        );
    }

    /// A field sent in both lists keeps the value it was sent with: every
    /// removal lands before any value is written, so the clear cannot win over
    /// the value from the same save.
    #[test]
    fn a_field_in_both_clear_and_the_values_keeps_the_value() {
        for fixture in ["sine.mp3", "sine.flac"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            write_clearable_fields(&path);

            let mut patch = blank_patch();
            patch.publisher = Some("Nuevo".into());
            patch.year = Some(2020);
            patch.clear = Some(vec!["publisher".into(), "year".into()]);
            edit_tags(&path, patch).unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            assert_eq!(
                publisher_of(&tag),
                Some("Nuevo".to_owned()),
                "{fixture}: the value wins over the clear"
            );
            assert_eq!(tag.year(), Some(2020), "{fixture}: the value wins for the year too");
        }
    }

    /// The disc twin of the `track` quirk pinned above: ID3v2 keeps the pair in
    /// one `TPOS` frame and uses `0` for "unknown", so clearing the number
    /// while the total stays reads back as disc 0. Vorbis and MP4 just drop the
    /// missing half.
    #[test]
    fn clearing_disc_while_keeping_the_disc_total_leaves_disc_zero_on_id3v2() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        let mut written = blank_patch();
        written.disc = Some(1);
        written.disc_total = Some(2);
        edit_tags(&path, written).expect("the disc pair first");
        assert_eq!(tags_of(&path).disk(), Some(1), "the disc was written");

        edit_tags(&path, clear_patch(&["disc"])).expect("only the number is cleared");

        let tag = tags_of(&path);
        assert_eq!(tag.disk(), Some(0), "ID3v2 has no number-less pair: 0 means unknown");
        assert_eq!(tag.disk_total(), Some(2), "the total stays");
    }

    /// Resolution happens before any removal, so a bad name is refused even
    /// when it comes first and a real field follows it in the same list.
    #[test]
    fn an_unknown_name_first_in_the_list_is_refused_and_the_file_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        write_clearable_fields(&path);
        let before = std::fs::read(&path).unwrap();

        let err = edit_tags(&path, clear_patch(&["label", "publisher"]))
            .expect_err("an unknown field name must be refused");
        assert!(err.contains("'label'"), "{err}");
        assert!(err.contains("is not a fixed tag field"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "refused means byte-identical");
        assert_eq!(
            clearable_fields(&path),
            (Some("Sello Original".into()), Some("Comentario".into()), Some(2022)),
            "the valid name behind the bad one was not applied either"
        );
    }

    // ---- the Orden tab's sort tags (S8) ----

    /// The three Orden names are part of the clear list, and an unknown name is
    /// still refused with the accepted list: a typo must never be a silent
    /// no-op that reports a save it did not make.
    #[test]
    fn the_orden_names_are_part_of_the_clear_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "sine.mp3");

        edit_tags(&path, clear_patch(&["titleSort", "artistSort", "albumSort"]))
            .expect("the three Orden fields must be clearable by name");

        let error = edit_tags(&path, clear_patch(&["titleSorted"])).unwrap_err();
        assert!(error.contains("titleSort"), "the refusal lists the accepted names: {error}");
    }

    /// The Orden values reach the file's own sort tags in both formats the
    /// dialog writes, and emptying one removes it again — the read the library
    /// does (`ItemKey::*SortOrder`) sees the value and then nothing.
    #[test]
    fn sort_tags_are_written_and_cleared_under_the_libraries_own_keys() {
        for fixture in ["sine.mp3", "sine.flac", "sine.m4a"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);

            let mut patch = blank_patch();
            patch.title_sort = Some("LArc en Ciel".into());
            patch.artist_sort = Some("Arc en Ciel".into());
            patch.album_sort = Some("Fullmetal".into());
            edit_tags(&path, patch).unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let text = |key: ItemKey| tags_of(&path).get_string(&key).map(str::trim).map(str::to_owned);
            assert_eq!(text(ItemKey::TrackTitleSortOrder), Some("LArc en Ciel".into()), "{fixture}: sort title");
            assert_eq!(text(ItemKey::TrackArtistSortOrder), Some("Arc en Ciel".into()), "{fixture}: sort artist");
            assert_eq!(text(ItemKey::AlbumTitleSortOrder), Some("Fullmetal".into()), "{fixture}: sort album");

            edit_tags(&path, clear_patch(&["titleSort", "artistSort", "albumSort"]))
                .unwrap_or_else(|e| panic!("{fixture}: {e}"));

            let tag = tags_of(&path);
            assert_eq!(tag.get_string(&ItemKey::TrackTitleSortOrder), None, "{fixture}: sort title cleared");
            assert_eq!(tag.get_string(&ItemKey::TrackArtistSortOrder), None, "{fixture}: sort artist cleared");
            assert_eq!(tag.get_string(&ItemKey::AlbumTitleSortOrder), None, "{fixture}: sort album cleared");
        }
    }

    // ---- custom tags (the dialog's Etiquetas tab, S7) ----

    fn pair(name: &str, value: &str) -> TagItemPair {
        TagItemPair { name: name.into(), value: value.into() }
    }

    /// A patch that carries only the custom part.
    fn custom_patch(custom: Option<Vec<TagItemPair>>, remove: Option<Vec<String>>) -> TagPatch {
        TagPatch {
            title: None,
            artist: None,
            album: None,
            genre: None,
            album_artist: None,
            year: None,
            track: None,
            disc: None,
            track_total: None,
            disc_total: None,
            publisher: None,
            composer: None,
            conductor: None,
            comments: None,
            grouping: None,
            title_sort: None,
            artist_sort: None,
            album_sort: None,
            custom,
            custom_remove: remove,
            clear: None,
        }
    }

    fn tags_of(path: &Path) -> lofty::tag::Tag {
        let file = lofty::read_from_path(path).unwrap();
        file.primary_tag().or_else(|| file.first_tag()).expect("tag").clone()
    }

    /// A pair written through the custom list survives, and the fifteen fixed
    /// fields keep their values in both formats this app writes (ID3v2 frames
    /// on MP3, Vorbis comments on FLAC).
    #[test]
    fn a_custom_pair_is_written_and_the_fixed_fields_are_untouched() {
        for fixture in ["sine.mp3", "sine.flac"] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            edit_tags(&path, tagged_patch()).expect("the fixed fields first");

            edit_tags(&path, custom_patch(Some(vec![pair("MY_RATING", "5")]), None))
                .expect("the custom pair must be written");

            let items = tag_items(&path).expect("the items must be readable");
            assert!(items.contains(&pair("MY_RATING", "5")), "{fixture}: {items:?}");
            // The fixed fields are not listed a second time under their raw name.
            for name in ["TITLE", "ARTIST", "ALBUM"] {
                assert!(
                    !items.iter().any(|item| item.name.eq_ignore_ascii_case(name)),
                    "{fixture}: {name} must not be listed: {items:?}"
                );
            }
            // And the fixed fields are still in the file exactly as written.
            let tag = tags_of(&path);
            assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".to_owned()), "{fixture}");
            assert_eq!(tag.artist().map(|t| t.trim().to_owned()), Some("Ai Higuchi".to_owned()), "{fixture}");
            assert_eq!(tag.album().map(|t| t.trim().to_owned()), Some("Attack on Titan".to_owned()), "{fixture}");
        }
    }

    /// Deleting one name deletes that name only: the other custom item and the
    /// fixed fields stay put.
    #[test]
    fn removing_a_custom_name_deletes_only_that_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");
        edit_tags(
            &path,
            custom_patch(Some(vec![pair("MY_MOOD", "Calm"), pair("MY_RATING", "5")]), None),
        )
        .expect("the pairs first");

        edit_tags(&path, custom_patch(None, Some(vec!["MY_RATING".into()])))
            .expect("removing one name must work");

        let items = tag_items(&path).unwrap();
        assert!(!items.iter().any(|item| item.name == "MY_RATING"), "{items:?}");
        assert!(items.contains(&pair("MY_MOOD", "Calm")), "{items:?}");
        let tag = tags_of(&path);
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".to_owned()));
        assert_eq!(tag.artist().map(|t| t.trim().to_owned()), Some("Ai Higuchi".to_owned()));
    }

    /// Absent means "leave alone", not "clear": a patch that carries no custom
    /// list must not touch the items the file already has.
    #[test]
    fn an_absent_custom_list_leaves_the_files_items_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");
        edit_tags(&path, custom_patch(Some(vec![pair("MY_RATING", "5")]), None)).expect("the pair");
        let before = all_tag_items(&path);

        let mut patch = custom_patch(None, None);
        patch.title = Some("Kaikai Kitan".into());
        edit_tags(&path, patch).expect("a fixed field alone must still write");

        let after = all_tag_items(&path);
        let custom: Vec<String> = after.iter().filter(|item| item.contains("MY_RATING")).cloned().collect();
        let before_custom: Vec<String> = before.iter().filter(|item| item.contains("MY_RATING")).cloned().collect();
        assert_eq!(custom.len(), 1, "{after:?}");
        assert_eq!(custom, before_custom, "{after:?}");
        // The control: the field that was sent really did change.
        assert_eq!(tags_of(&path).title().map(|t| t.trim().to_owned()), Some("Kaikai Kitan".to_owned()));
    }

    /// The name rules, per tag type: what each format can really carry, and the
    /// field names that never become a custom tag.
    #[test]
    fn a_custom_name_is_resolved_by_the_files_own_format() {
        // Free-form names the formats really keep.
        assert!(matches!(
            custom_item_key(TagType::Id3v2, "MY_RATING"),
            Ok(ItemKey::Unknown(name)) if name == "MY_RATING"
        ));
        assert!(matches!(
            custom_item_key(TagType::VorbisComments, "MY_RATING"),
            Ok(ItemKey::Unknown(name)) if name == "MY_RATING"
        ));
        assert!(matches!(
            custom_item_key(TagType::Mp4Ilst, "----:com.apple.iTunes:MY_RATING"),
            Ok(ItemKey::Unknown(name)) if name == "----:com.apple.iTunes:MY_RATING"
        ));
        // A name the format knows is a *typed* tag: the writer either drops it
        // or cannot read back what it wrote, so this list does not edit it.
        for (tag_type, name) in [
            (TagType::VorbisComments, "MOOD"),
            (TagType::Id3v2, "TSSE"),
            (TagType::Id3v2, "TDOR"),
            (TagType::Id3v2, "TMCL"),
        ] {
            let error = custom_item_key(tag_type, name).expect_err("a typed key is refused");
            assert!(error.contains("typed tag"), "{tag_type:?} + {name:?}: {error}");
        }
        // And what cannot be written is refused, whichever way it fails.
        for (tag_type, name) in [
            (TagType::Id3v2, "MOOD"),                 // four characters: a frame id
            (TagType::Id3v2, "   "),                  // no name at all
            (TagType::Id3v2, "TITLE"),                // a fixed field's plain name
            (TagType::Id3v2, "TIT2"),                 // a fixed field's native name
            (TagType::VorbisComments, "MY=TAG"),      // '=' is not a Vorbis key
            (TagType::VorbisComments, "ACENTUÁDO"),
            (TagType::Mp4Ilst, "MY_RATING"),          // a bare name is not a free-form item
            (TagType::Id3v1, "MY_RATING"),            // no free-form items in an ID3v1 tag
        ] {
            assert!(
                custom_item_key(tag_type, name).is_err(),
                "{tag_type:?} + {name:?} must be refused"
            );
        }
    }

    /// A name the file cannot carry faithfully is refused before anything is
    /// written, so the bytes stay exactly as they were.
    #[test]
    fn a_refused_custom_name_leaves_the_original_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");
        let original = std::fs::read(&path).unwrap();

        for patch in [
            // No name at all.
            custom_patch(Some(vec![pair("   ", "x")]), None),
            // A name one of the fifteen fields already owns.
            custom_patch(None, Some(vec!["TITLE".into()])),
            // Four characters is an ID3v2 frame id, not a free tag name.
            custom_patch(Some(vec![pair("MOOD", "Calm")]), None),
        ] {
            let error = edit_tags(&path, patch).expect_err("the name must be refused");
            assert!(!error.trim().is_empty(), "a refusal must say why");
            assert_eq!(std::fs::read(&path).unwrap(), original, "{error}");
        }
        // Not a partial write either: the fixed fields are still there, and no
        // temporary copy was left behind.
        let tag = tags_of(&path);
        assert_eq!(tag.title().map(|t| t.trim().to_owned()), Some("Punchline".to_owned()));
        assert_eq!(entries(dir.path()), vec!["song.mp3".to_string()]);
    }

    // ---- the invariants the Etiquetas tab depends on (independent review, L7) ----

    /// Put items into the file's own tag the way another tagger would, without
    /// going through this module's validation: that is what makes a foreign
    /// spelling a real case instead of a hypothetical one.
    fn put_raw_items(path: &Path, items: &[(&str, &str)]) {
        let mut file = lofty::read_from_path(path).unwrap();
        if file.primary_tag().is_none() && file.first_tag().is_none() {
            file.insert_tag(Tag::new(file.primary_tag_type()));
        }
        {
            let tag = if let Some(tag) = file.primary_tag_mut() {
                tag
            } else {
                file.first_tag_mut().expect("a tag")
            };
            for (name, value) in items {
                tag.insert_unchecked(TagItem::new(
                    ItemKey::Unknown((*name).to_string()),
                    ItemValue::Text((*value).to_string()),
                ));
            }
        }
        file.save_to_path(path, lofty::config::WriteOptions::default())
            .expect("the foreign items must be written");
    }

    /// A WAV written to disk with its RIFF size field telling the truth.
    fn write_wav(path: &Path) {
        // The synthetic RIFF header in `wav_bytes` understates the file length;
        // lofty appends tags after the declared stream, so a correct size is
        // needed for them to be found again on the next read.
        let mut bytes = wav_bytes();
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        std::fs::write(path, &bytes).unwrap();
    }

    /// A WAV whose only tag is the format's own RIFF INFO chunk: `edit_tags`
    /// would have attached an ID3v2 tag, so the RIFF case is built here.
    fn put_riff_info_items(path: &Path, items: &[(&str, &str)]) {
        write_wav(path);
        let mut file = lofty::read_from_path(path).unwrap();
        let mut tag = Tag::new(TagType::RiffInfo);
        for (name, value) in items {
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown((*name).to_string()),
                ItemValue::Text((*value).to_string()),
            ));
        }
        file.insert_tag(tag);
        file.save_to_path(path, lofty::config::WriteOptions::default())
            .expect("the RIFF INFO tag must be written");
    }

    /// Order-insensitive form of a listing: rewriting an item moves it to the
    /// end of the tag, so the round trip is about the pairs, not their order.
    fn sorted(mut items: Vec<TagItemPair>) -> Vec<TagItemPair> {
        items.sort_by(|a, b| a.name.cmp(&b.name).then(a.value.cmp(&b.value)));
        items
    }

    /// The sello as the file really stores it: the fixed field writes
    /// `ItemKey::Publisher` and lofty's ID3v2 map reads that same `TPUB` frame
    /// back as `ItemKey::Label`.
    fn publisher_of(tag: &Tag) -> Option<String> {
        tag.get_string(&ItemKey::Publisher)
            .or_else(|| tag.get_string(&ItemKey::Label))
            .map(|value| value.trim().to_owned())
    }

    /// The invariant the tab rests on: every row it lists can be sent back
    /// verbatim and removed again.
    ///
    /// A FLAC tagged by another tool carries `ALBUM ARTIST`, `TRACK` and
    /// `DISC`, which lofty leaves as `Unknown`: the tab listed them and the
    /// writer refused them, and because the tab re-sends **every** row, that
    /// file could never be saved from the dialog again — not even by deleting
    /// the row.
    #[test]
    fn every_item_the_tab_lists_can_be_saved_back_and_removed() {
        for (fixture, foreign) in [
            ("sine.mp3", &[("MY_RATING", "5")][..]),
            (
                "sine.flac",
                &[
                    ("ALBUM ARTIST", "Ai Higuchi"),
                    ("TRACK", "7"),
                    ("DISC", "1"),
                    ("MY_RATING", "5"),
                ][..],
            ),
            ("sine.ogg", &[("ALBUM ARTIST", "Ai Higuchi"), ("MY_RATING", "5")][..]),
            ("sine.m4a", &[("----:com.apple.iTunes:MY_RATING", "5")][..]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            edit_tags(&path, tagged_patch()).expect("the fixed fields first");
            put_raw_items(&path, foreign);

            let listed = tag_items(&path).expect("the items must be readable");
            assert!(!listed.is_empty(), "{fixture}: nothing to prove with an empty list");
            // Exactly what the tab sends: every row it shows, unchanged.
            edit_tags(&path, custom_patch(Some(listed.clone()), None)).unwrap_or_else(|error| {
                panic!("{fixture}: the listed items must be writable: {error}")
            });
            assert_eq!(
                sorted(listed.clone()),
                sorted(tag_items(&path).unwrap()),
                "{fixture}: the same pairs must come back"
            );
            // And every one of them can be deleted, the other half of the tab.
            for item in &listed {
                edit_tags(&path, custom_patch(None, Some(vec![item.name.clone()])))
                    .unwrap_or_else(|error| {
                        panic!("{fixture}: '{}' must be removable: {error}", item.name)
                    });
            }
            let left = tag_items(&path).unwrap();
            assert!(left.is_empty(), "{fixture}: every listed name is gone: {left:?}");
        }
    }

    /// The sello field writes `TPUB`, and lofty reads that same frame back as
    /// `ItemKey::Label` — a key the fixed set used to miss. The tab listed
    /// `TPUB`, typing it rewrote the sello and deleting the row erased it.
    #[test]
    fn a_custom_name_cannot_reach_the_publisher_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.mp3", "song.mp3");
        let mut patch = tagged_patch();
        patch.publisher = Some("Sello Original".into());
        edit_tags(&path, patch).expect("the sello first");
        assert_eq!(publisher_of(&tags_of(&path)), Some("Sello Original".to_owned()));

        let listed = tag_items(&path).unwrap();
        assert!(
            !listed.iter().any(|item| matches!(
                item.name.as_str(),
                "TPUB" | "LABEL" | "PUBLISHER"
            )),
            "the sello is not a custom name: {listed:?}"
        );
        // Neither writable…
        let error = edit_tags(&path, custom_patch(Some(vec![pair("TPUB", "Otro")]), None))
            .expect_err("TPUB is the sello frame");
        assert!(error.contains("fixed field"), "{error}");
        // …nor removable.
        let error = edit_tags(&path, custom_patch(None, Some(vec!["TPUB".into()])))
            .expect_err("TPUB is the sello frame");
        assert!(error.contains("fixed field"), "{error}");
        // The MP4 spelling is not the sello on MP4 (no publisher mapping
        // there): `an_mp4_label_item_is_editable` proves the other half.
        assert_eq!(
            publisher_of(&tags_of(&path)),
            Some("Sello Original".to_owned()),
            "a refused save must not touch the sello"
        );
    }

    /// The documented order: removals first, values after, so a name the caller
    /// dropped and re-added in one save keeps the value it sent.
    #[test]
    fn a_name_written_and_removed_in_one_save_keeps_the_written_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");
        edit_tags(&path, custom_patch(Some(vec![pair("MY_RATING", "3")]), None))
            .expect("the pair");

        edit_tags(
            &path,
            custom_patch(Some(vec![pair("MY_RATING", "9")]), Some(vec!["MY_RATING".into()])),
        )
        .expect("one save that drops and re-adds the same name");

        let items = tag_items(&path).unwrap();
        assert!(items.contains(&pair("MY_RATING", "9")), "{items:?}");
    }

    /// MP4 has no free-form *name*: its only spelling is `----:mean:name`, and
    /// the pair must survive a save and a removal like any other.
    #[test]
    fn an_mp4_free_form_pair_round_trips_through_a_save() {
        let name = "----:com.apple.iTunes:MY_RATING";
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.m4a", "song.m4a");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");

        edit_tags(&path, custom_patch(Some(vec![pair(name, "5")]), None))
            .expect("the free-form pair must be written");

        let listed = tag_items(&path).unwrap();
        assert!(listed.contains(&pair(name, "5")), "{listed:?}");
        // A bare name is not the shape the format has, and it is said so.
        let error = custom_item_key(TagType::Mp4Ilst, "MY_RATING")
            .expect_err("a bare name is not an MP4 free-form item");
        assert!(error.contains("----"), "{error}");

        // The listed name is what the tab sends back, and it is removable.
        edit_tags(&path, custom_patch(Some(listed.clone()), None)).expect("send it back");
        edit_tags(&path, custom_patch(None, Some(vec![name.to_string()]))).expect("remove it");
        assert!(
            !tag_items(&path).unwrap().iter().any(|item| item.name == name),
            "removed means gone"
        );
    }

    /// Only ID3v2 fuses `Publisher` and `Label` into the one `TPUB` frame.
    /// Vorbis keeps its sello in `PUBLISHER`; `LABEL` there is a plain item of
    /// its own, so the alias rule must not hide it from the tab.
    #[test]
    fn vorbis_label_is_not_the_publisher_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.flac", "song.flac");
        let mut patch = tagged_patch();
        patch.publisher = Some("Sello Original".into());
        edit_tags(&path, patch).expect("the sello first");
        put_raw_items(&path, &[("LABEL", "Subsello")]);

        // Listed, because on a FLAC it is not the sello.
        let listed = tag_items(&path).unwrap();
        assert!(listed.contains(&pair("LABEL", "Subsello")), "{listed:?}");

        // Writable, and the value comes back.
        edit_tags(&path, custom_patch(Some(vec![pair("LABEL", "Compilado")]), None))
            .expect("LABEL is a plain Vorbis item next to PUBLISHER");
        assert!(
            tag_items(&path).unwrap().contains(&pair("LABEL", "Compilado")),
            "the written value must be readable back"
        );
        // …and the sello kept its own value the whole time.
        assert_eq!(publisher_of(&tags_of(&path)), Some("Sello Original".to_owned()));
        assert_eq!(
            tags_of(&path).get_string(&ItemKey::Label).map(|v| v.trim().to_owned()),
            Some("Compilado".to_owned())
        );

        // Removable too: the removal uses the key the reader answered, not a
        // raw name no item carries.
        edit_tags(&path, custom_patch(None, Some(vec!["LABEL".into()])))
            .expect("LABEL can be removed like any other pair");
        assert!(
            !tag_items(&path).unwrap().iter().any(|item| item.name == "LABEL"),
            "removed means gone"
        );
        assert_eq!(publisher_of(&tags_of(&path)), Some("Sello Original".to_owned()));
    }

    /// MP4 has no publisher mapping at all, so `----:com.apple.iTunes:LABEL`
    /// is a plain free-form item there — and the tab edits it like any other.
    #[test]
    fn an_mp4_label_item_is_editable() {
        const NAME: &str = "----:com.apple.iTunes:LABEL";
        let dir = tempfile::tempdir().unwrap();
        let path = fixture_copy(dir.path(), "sine.m4a", "song.m4a");
        edit_tags(&path, tagged_patch()).expect("the fixed fields first");
        let fixed = all_tag_items(&path);

        put_raw_items(&path, &[(NAME, "Sello MP4")]);
        let listed = tag_items(&path).unwrap();
        assert!(listed.contains(&pair(NAME, "Sello MP4")), "{listed:?}");

        edit_tags(&path, custom_patch(Some(vec![pair(NAME, "Otro sello")]), None))
            .expect("the MP4 label item is a free-form pair");
        assert!(
            tag_items(&path).unwrap().contains(&pair(NAME, "Otro sello")),
            "the written value must be readable back"
        );

        edit_tags(&path, custom_patch(None, Some(vec![NAME.to_string()])))
            .expect("it can be removed like any other pair");
        assert!(
            !tag_items(&path).unwrap().iter().any(|item| item.name == NAME),
            "removed means gone"
        );
        assert_eq!(all_tag_items(&path), fixed, "no fixed field changed");
    }

    /// A pair with no value is not a tag: the Vorbis and MP4 writers drop the
    /// row while the save still reports success, so the next read shows it
    /// gone. Reporting that as saved is the lie this refuses.
    #[test]
    fn an_empty_custom_value_is_not_reported_as_saved() {
        for (fixture, name) in [
            ("sine.mp3", "MY_RATING"),
            ("sine.flac", "MY_RATING"),
            ("sine.m4a", "----:com.apple.iTunes:MY_RATING"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture_copy(dir.path(), fixture, fixture);
            edit_tags(&path, tagged_patch()).expect("the fixed fields first");
            let original = std::fs::read(&path).unwrap();

            let error = edit_tags(&path, custom_patch(Some(vec![pair(name, "")]), None))
                .expect_err("an empty value is not a tag");
            assert!(error.contains("has no value"), "{fixture}: {error}");
            assert_eq!(
                std::fs::read(&path).unwrap(),
                original,
                "{fixture}: a refused save must not touch the file"
            );
            // The other half of the same rule: a row the tab lists must be
            // savable, so an empty value is never listed either.
            assert!(
                !tag_items(&path)
                    .unwrap()
                    .iter()
                    .any(|item| item.value.trim().is_empty()),
                "{fixture}: an empty value cannot come back from a save"
            );
        }
    }

    /// The four tag types with no free-form namespace of their own refuse the
    /// name instead of dropping it: ID3v1, RIFF INFO, APE and the AIFF text
    /// chunks. That is about the tag the file already carries — `edit_tags`
    /// attaches an ID3v2 tag to a WAV/AIFF that has none, so the same pair does
    /// work there — and the tab must not list a name the writer refuses.
    #[test]
    fn formats_without_a_free_form_carrier_refuse_the_name() {
        for tag_type in [TagType::Id3v1, TagType::RiffInfo, TagType::Ape, TagType::AiffText] {
            let error = custom_item_key(tag_type, "MY_RATING")
                .expect_err("no free-form carrier in this tag type");
            assert!(error.contains("free-form"), "{tag_type:?}: {error}");
        }

        // A WAV whose only tag is its RIFF INFO chunk: the refusal is what the
        // dialog needs, and it must leave the file alone instead of listing a
        // row every save would then bounce on.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        put_riff_info_items(&path, &[("MYRT", "5")]);
        assert_eq!(tags_of(&path).tag_type(), TagType::RiffInfo);
        let original = std::fs::read(&path).unwrap();

        let listed = tag_items(&path).unwrap();
        assert!(
            !listed.iter().any(|item| item.name == "MYRT"),
            "a name the writer refuses is not listed: {listed:?}"
        );
        let error = edit_tags(&path, custom_patch(Some(vec![pair("MYRT", "9")]), None))
            .expect_err("RIFF INFO has no free-form carrier");
        assert!(error.contains("free-form"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), original, "nothing was written");

        // The other half of the sentence: a WAV with no tag at all gets a fresh
        // ID3v2 tag, so the same free-form pair works there.
        let plain = dir.path().join("plain.wav");
        write_wav(&plain);
        edit_tags(&plain, custom_patch(Some(vec![pair("MY_RATING", "5")]), None))
            .expect("a WAV without a tag gets an ID3v2 one");
        assert_eq!(tags_of(&plain).tag_type(), TagType::Id3v2);
        assert!(
            tag_items(&plain).unwrap().contains(&pair("MY_RATING", "5")),
            "the pair is readable back"
        );
    }
}
