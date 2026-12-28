//! Entries-style `Accept` negotiation (v1-entries-020).

use std::str::FromStr;

use axum::http::HeaderValue;
use headers_accept::Accept;
use mediatype::MediaType;
use mediatype::names::{APPLICATION, CSV, JSON, PLAIN, TAB_SEPARATED_VALUES, TEXT};

/// Text encodings for an entries-style GET. Plain and Tsv share the tab renderer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextFormat {
    Plain,
    Tsv,
    Csv,
}

impl TextFormat {
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Plain => "text/plain; charset=utf-8",
            Self::Tsv => "text/tab-separated-values; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
        }
    }

    /// Tab for Plain/Tsv, comma for Csv.
    pub fn separator(self) -> u8 {
        match self {
            Self::Plain | Self::Tsv => b'\t',
            Self::Csv => b',',
        }
    }
}

/// Entries-style GET formats (v1-entries-020).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntriesFormat {
    Text(TextFormat),
    Json,
}

const TEXT_PLAIN: MediaType<'static> = MediaType::new(TEXT, PLAIN);
const TEXT_TSV: MediaType<'static> = MediaType::new(TEXT, TAB_SEPARATED_VALUES);
const TEXT_CSV: MediaType<'static> = MediaType::new(TEXT, CSV);
const APPLICATION_JSON: MediaType<'static> = MediaType::new(APPLICATION, JSON);

/// Nightscout `res.format` order for entries.
const CANDIDATES: &[MediaType<'static>] = &[TEXT_PLAIN, TEXT_TSV, TEXT_CSV, APPLICATION_JSON];

/// Missing or empty `Accept` → Plain. Unparsable → Json. `*/*` → Plain.
/// No match (`text/html`, unknown) → Json.
pub fn negotiate_entries(accept: Option<&HeaderValue>) -> EntriesFormat {
    let Some(value) = accept else {
        return EntriesFormat::Text(TextFormat::Plain);
    };
    let Ok(text) = value.to_str() else {
        return EntriesFormat::Json;
    };
    if text.is_empty() {
        return EntriesFormat::Text(TextFormat::Plain);
    }
    let Ok(parsed) = Accept::from_str(text) else {
        return EntriesFormat::Json;
    };
    match parsed.negotiate(CANDIDATES) {
        Some(chosen) if *chosen == TEXT_PLAIN => EntriesFormat::Text(TextFormat::Plain),
        Some(chosen) if *chosen == TEXT_TSV => EntriesFormat::Text(TextFormat::Tsv),
        Some(chosen) if *chosen == TEXT_CSV => EntriesFormat::Text(TextFormat::Csv),
        Some(_) | None => EntriesFormat::Json,
    }
}
