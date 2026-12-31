//! One reading, on the worker: flatten, look for a QR code, build the unified language list,
//! choose the reader and read. Nothing read is logged, and nothing here can be printed.

use std::sync::Arc;

use tt_core::capture::{Picture, qr};
use tt_win::ocr::catalog::{WINDOWS_OCR_LANGUAGES, same_tag};
use tt_win::ocr::{Cancel, matching};

use super::system::Readers;
use super::texts;
use crate::output::flattened;
use crate::shot::Shot;

/// Empty setting means `Automatic` (follow the user's Windows languages).
pub(crate) const AUTOMATIC: &str = "";
/// The language the downloaded Tesseract engine reads when Windows lacks it.
pub(crate) const VIETNAMESE: &str = "vi";
pub(crate) const VIETNAMESE_NATIVE: &str = "Ti\u{1ebf}ng Vi\u{1ec7}t";
pub(crate) const VIETNAMESE_ENGLISH: &str = "Vietnamese";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engine {
    Windows,
    Tesseract,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Automatic,
    WindowsInstalled,
    TesseractInstalled,
    WindowsDownload {
        capability: &'static str,
        english_name: &'static str,
    },
    TesseractDownload,
}

/// One row in the unified, searchable language list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LanguageChoice {
    /// `""` for `Automatic`, else the BCP-47 tag.
    pub tag: String,
    /// Displayed in its own language (`Tiếng Việt`, `日本語`, `Deutsch`, `Automatic`).
    pub name: String,
    /// Folded search haystack (native name, display/English name, tag).
    pub search: String,
    /// Secondary badge or resolved language (`"Download"`, `"Download · 16 MB"`, or `""`).
    pub detail: String,
    pub source: Source,
    pub installed: bool,
    pub user_preferred: bool,
}

/// What the user is asked to install when picking a missing language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OfferKind {
    Tesseract {
        size: u64,
    },
    Windows {
        tag: String,
        name: String,
        english_name: String,
        capability: &'static str,
        packaged: bool,
    },
}

/// What the language picker and tooltip show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    pub languages: Vec<LanguageChoice>,
    /// Index into `languages` of the active choice.
    pub language: usize,
    /// Resolved engine used for this reading, shown only in a tooltip/detail.
    pub active_engine: Option<Engine>,
}

impl Listing {
    pub(crate) fn engine_tip(&self) -> &'static str {
        match self.active_engine {
            Some(Engine::Windows) => texts::ENGINE_WINDOWS_TIP,
            Some(Engine::Tesseract) => texts::ENGINE_TESSERACT_TIP,
            None => "",
        }
    }

    pub(crate) fn active(&self) -> Option<&LanguageChoice> {
        self.languages.get(self.language)
    }
}

pub(crate) enum Outcome {
    Text(String),
    Codes(Vec<qr::QrCode>),
    /// The chosen language is not installed yet; ask the user once before downloading.
    Offer(OfferKind),
    Failed(&'static str),
    Cancelled,
}

pub(crate) struct Request {
    pub shot: Shot,
    /// The flattened picture of an earlier reading.
    pub flat: Option<Arc<Picture>>,
    /// The `ocr_language` setting (`""` = Automatic).
    pub setting: String,
    /// Explicitly chosen in the panel (`Some("")` = Automatic).
    pub language: Option<String>,
    /// The first reading looks for QR codes first.
    pub codes: bool,
}

pub(crate) struct Answer {
    pub flat: Option<Arc<Picture>>,
    pub listing: Listing,
    pub outcome: Outcome,
}

fn primary_subtag(tag: &str) -> &str {
    tag.split('-').next().unwrap_or("")
}

/// Lowercases and folds common Latin/Vietnamese diacritics so typing `tieng viet` finds
/// `Tiếng Việt` and `francais` finds `Français`.
pub(crate) fn fold_search(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        for lower in ch.to_lowercase() {
            let folded = match lower {
                'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ'
                | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ä' | 'å' => 'a',
                'ć' | 'č' | 'ç' => 'c',
                'đ' | 'ď' => 'd',
                'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ě' | 'ë' => {
                    'e'
                }
                'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' | 'î' | 'ï' => 'i',
                'ł' => 'l',
                'ń' | 'ň' | 'ñ' => 'n',
                'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ'
                | 'ờ' | 'ở' | 'ỡ' | 'ợ' | 'ö' | 'ø' => 'o',
                'ř' => 'r',
                'ś' | 'š' | 'ş' | 'ș' => 's',
                'ť' | 'ţ' | 'ț' => 't',
                'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' | 'ů' | 'ü' => {
                    'u'
                }
                'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'ÿ' => 'y',
                'ź' | 'ž' | 'ż' => 'z',
                other => other,
            };
            out.push(folded);
        }
    }
    out
}

pub(crate) fn matches_query(choice: &LanguageChoice, query: &str) -> bool {
    let query = fold_search(query.trim());
    if query.is_empty() {
        return true;
    }
    query
        .split_whitespace()
        .all(|token| choice.search.contains(token))
}

fn search_haystack(native: &str, display: &str, english: &str, tag: &str) -> String {
    fold_search(&format!("{native} {display} {english} {tag}"))
}

fn user_rank(tag: &str, user_languages: &[String]) -> Option<usize> {
    user_languages
        .iter()
        .position(|u| same_tag(u, tag))
        .or_else(|| {
            let p = primary_subtag(tag);
            user_languages
                .iter()
                .position(|u| primary_subtag(u).eq_ignore_ascii_case(p))
        })
}

/// Builds the single unified language list:
/// 1. `Automatic` (first)
/// 2. Installed user Windows languages (in Windows preference order)
/// 3. Other installed languages (Windows + Tesseract Vietnamese), A-Z
/// 4. Downloadable user Windows languages (in Windows preference order)
/// 5. Other downloadable languages (remaining Windows FODs + Tesseract Vietnamese), A-Z
pub(crate) fn listing(readers: &dyn Readers, setting: &str, chosen: Option<&str>) -> Listing {
    let windows = readers.languages();
    let user = readers.user_languages();
    let tesseract_installed = readers.installed();
    let tesseract_mb = texts::megabytes(readers.download_size());
    let mut entries: Vec<LanguageChoice> = Vec::new();

    // 1. All installed Windows OCR languages (using their native names).
    for lang in &windows {
        let catalog = tt_win::ocr::catalog::lookup(&lang.tag);
        let english = catalog.map_or(lang.display_name.as_str(), |e| e.english_name);
        let name = if lang.name.trim().is_empty() {
            catalog.map_or(lang.tag.as_str(), |e| e.native_name)
        } else {
            lang.name.as_str()
        };
        entries.push(LanguageChoice {
            tag: lang.tag.clone(),
            name: name.to_owned(),
            search: search_haystack(name, &lang.display_name, english, &lang.tag),
            detail: String::new(),
            source: Source::WindowsInstalled,
            installed: true,
            user_preferred: user_rank(&lang.tag, &user).is_some(),
        });
    }

    // 2. Vietnamese via Tesseract when Windows has no native Vietnamese OCR.
    if matching(&windows, VIETNAMESE).is_none() {
        let user_pref = user_rank(VIETNAMESE, &user).is_some();
        let (source, installed, detail) = if tesseract_installed {
            (Source::TesseractInstalled, true, String::new())
        } else {
            (
                Source::TesseractDownload,
                false,
                format!("Download \u{b7} {tesseract_mb} MB"),
            )
        };
        entries.push(LanguageChoice {
            tag: VIETNAMESE.to_owned(),
            name: VIETNAMESE_NATIVE.to_owned(),
            search: search_haystack(
                VIETNAMESE_NATIVE,
                VIETNAMESE_ENGLISH,
                VIETNAMESE_ENGLISH,
                "vi vi-VN",
            ),
            detail,
            source,
            installed,
            user_preferred: user_pref,
        });
    }

    // 3. All remaining downloadable Windows OCR FOD languages.
    for entry in WINDOWS_OCR_LANGUAGES {
        if windows.iter().any(|w| same_tag(&w.tag, entry.tag)) {
            continue;
        }
        let detail = match entry.size_mb {
            Some(mb) => format!("Download \u{b7} {mb} MB"),
            None => "Download".to_owned(),
        };
        entries.push(LanguageChoice {
            tag: entry.tag.to_owned(),
            name: entry.native_name.to_owned(),
            search: search_haystack(
                entry.native_name,
                entry.english_name,
                entry.english_name,
                entry.tag,
            ),
            detail,
            source: Source::WindowsDownload {
                capability: entry.capability,
                english_name: entry.english_name,
            },
            installed: false,
            user_preferred: user_rank(entry.tag, &user).is_some(),
        });
    }

    // Sort: installed first (user's Windows languages on top, then A-Z by own name),
    // then downloadable (user's Windows languages on top, then A-Z by own name).
    entries.sort_by(|a, b| {
        b.installed
            .cmp(&a.installed)
            .then_with(|| {
                let ra = user_rank(&a.tag, &user).unwrap_or(usize::MAX);
                let rb = user_rank(&b.tag, &user).unwrap_or(usize::MAX);
                ra.cmp(&rb)
            })
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    // Resolve what `Automatic` uses right now so we can show it as a helpful detail.
    let auto_target = resolve_automatic(&entries, &user);
    let auto_detail = auto_target
        .map(|choice| choice.name.clone())
        .unwrap_or_default();

    let mut languages = Vec::with_capacity(entries.len() + 1);
    languages.push(LanguageChoice {
        tag: AUTOMATIC.to_owned(),
        name: "Automatic".to_owned(),
        search: "automatic auto default windows".to_owned(),
        detail: auto_detail,
        source: Source::Automatic,
        installed: true,
        user_preferred: true,
    });
    languages.extend(entries);

    // Determine active selection.
    let wanted = chosen.unwrap_or(setting).trim();
    let selected = if wanted.is_empty() {
        0
    } else {
        languages
            .iter()
            .position(|l| !l.tag.is_empty() && same_tag(&l.tag, wanted))
            .or_else(|| {
                let p = primary_subtag(wanted);
                languages.iter().position(|l| {
                    !l.tag.is_empty() && primary_subtag(&l.tag).eq_ignore_ascii_case(p)
                })
            })
            .unwrap_or(0)
    };

    let active_engine = resolve_target(&languages, selected, &user).and_then(|c| match c.source {
        Source::WindowsInstalled => Some(Engine::Windows),
        Source::TesseractInstalled => Some(Engine::Tesseract),
        _ => None,
    });

    Listing {
        languages,
        language: selected,
        active_engine,
    }
}

fn resolve_automatic<'a>(
    entries: &'a [LanguageChoice],
    user: &[String],
) -> Option<&'a LanguageChoice> {
    // Prefer the first user Windows language that is already installed.
    for tag in user {
        if let Some(found) = entries
            .iter()
            .find(|e| e.installed && same_tag(&e.tag, tag))
        {
            return Some(found);
        }
        let p = primary_subtag(tag);
        if let Some(found) = entries
            .iter()
            .find(|e| e.installed && primary_subtag(&e.tag).eq_ignore_ascii_case(p))
        {
            return Some(found);
        }
    }
    // Else any installed language.
    if let Some(found) = entries.iter().find(|e| e.installed) {
        return Some(found);
    }
    // Else the first user language that can be downloaded (offers install).
    for tag in user {
        if let Some(found) = entries.iter().find(|e| same_tag(&e.tag, tag)) {
            return Some(found);
        }
        let p = primary_subtag(tag);
        if let Some(found) = entries
            .iter()
            .find(|e| primary_subtag(&e.tag).eq_ignore_ascii_case(p))
        {
            return Some(found);
        }
    }
    entries.first()
}

fn resolve_target<'a>(
    languages: &'a [LanguageChoice],
    selected: usize,
    user: &[String],
) -> Option<&'a LanguageChoice> {
    let choice = languages.get(selected)?;
    match choice.source {
        Source::Automatic => resolve_automatic(&languages[1..], user),
        _ => Some(choice),
    }
}

pub(crate) fn run(readers: &dyn Readers, request: Request, cancel: &Cancel) -> Answer {
    let Request {
        shot,
        flat,
        setting,
        language,
        codes,
    } = request;
    let done = |flat, listing, outcome| Answer {
        flat,
        listing,
        outcome,
    };
    let flat = match flat {
        Some(flat) => flat,
        // hidden areas are painted over before anything looks at the picture
        None => match flattened(&shot) {
            Ok(std::borrow::Cow::Borrowed(_)) => Arc::clone(&shot.base),
            Ok(std::borrow::Cow::Owned(picture)) => Arc::new(picture),
            Err(_) => return done(None, Listing::default(), Outcome::Failed(texts::NO_MEMORY)),
        },
    };
    if codes && !cancel.is_cancelled() {
        let found = qr::read(&flat);
        if !found.is_empty() {
            return done(Some(flat), Listing::default(), Outcome::Codes(found));
        }
    }
    if cancel.is_cancelled() {
        return done(Some(flat), Listing::default(), Outcome::Cancelled);
    }
    let listing = listing(readers, &setting, language.as_deref());
    let outcome = read(readers, &flat, &listing, cancel);
    done(Some(flat), listing, outcome)
}

fn read(readers: &dyn Readers, picture: &Picture, listing: &Listing, cancel: &Cancel) -> Outcome {
    let user = readers.user_languages();
    let Some(target) = resolve_target(&listing.languages, listing.language, &user) else {
        return Outcome::Failed(texts::NO_READER);
    };
    let failed = |text: Option<&'static str>| text.map_or(Outcome::Cancelled, Outcome::Failed);
    match &target.source {
        Source::WindowsInstalled => match readers.windows_read(picture, &target.tag, cancel) {
            Ok(text) => Outcome::Text(text),
            Err(error) => failed(texts::windows_error(error)),
        },
        Source::TesseractInstalled => match readers.engine_read(picture, cancel) {
            Ok(text) => Outcome::Text(text),
            Err(error) => failed(texts::engine_error(&error)),
        },
        Source::TesseractDownload => Outcome::Offer(OfferKind::Tesseract {
            size: readers.download_size(),
        }),
        Source::WindowsDownload {
            capability,
            english_name,
        } => Outcome::Offer(OfferKind::Windows {
            tag: target.tag.clone(),
            name: target.name.clone(),
            english_name: (*english_name).to_owned(),
            capability,
            packaged: readers.is_packaged(),
        }),
        Source::Automatic => Outcome::Failed(texts::NO_READER),
    }
}
