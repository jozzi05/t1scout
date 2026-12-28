//! Nightscout v1 format suffixes: strip `.<ext>` on the last path segment and set `Accept`.
//!
//! Mounted only under `/api/v1/`, matching `lib/api/index.js:42-44`. Lower-case names only
//! (`express-extension-to-accept.js:19-27`): `.JSON` leaves the path and `Accept` unchanged.

use axum::extract::Request;
use axum::http::{HeaderValue, Uri, header};
use axum::middleware::Next;
use axum::response::Response;

/// Recognised Nightscout suffixes. Lower-case names only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Suffix {
    Json,
    Svg,
    Csv,
    Txt,
    Png,
    Html,
    Tsv,
}

impl Suffix {
    /// Exact lower-case match of a recognised suffix name.
    pub fn parse(ext: &str) -> Option<Self> {
        match ext {
            "json" => Some(Self::Json),
            "svg" => Some(Self::Svg),
            "csv" => Some(Self::Csv),
            "txt" => Some(Self::Txt),
            "png" => Some(Self::Png),
            "html" => Some(Self::Html),
            "tsv" => Some(Self::Tsv),
            _ => None,
        }
    }

    /// `Accept` value Nightscout writes for this suffix.
    pub fn accept_value(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::Svg => "image/svg+xml",
            Self::Csv => "text/csv",
            Self::Txt => "text/plain",
            Self::Png => "image/png",
            Self::Html => "text/html",
            Self::Tsv => "text/tab-separated-values",
        }
    }
}

/// Path and `Accept` after a recognised `/api/v1/….<suffix>` rewrite. `None` means leave the request.
pub(crate) fn rewrite_v1_suffix(path: &str) -> Option<(String, &'static str)> {
    let rest = path.strip_prefix("/api/v1/")?;
    if rest.is_empty() {
        return None;
    }
    let (dir, last) = path.rsplit_once('/')?;
    let (stem, ext) = last.rsplit_once('.')?;
    let suffix = Suffix::parse(ext)?;
    let mut rewritten = String::with_capacity(dir.len() + 1 + stem.len());
    rewritten.push_str(dir);
    rewritten.push('/');
    rewritten.push_str(stem);
    Some((rewritten, suffix.accept_value()))
}

/// Rewritten URI and `Accept` after a recognised suffix. Query string is kept. `None` means leave.
pub(crate) fn rewrite_uri(uri: &Uri) -> Option<(Uri, &'static str)> {
    let path = uri.path();
    let query = uri.query();
    let (rewritten, accept) = rewrite_v1_suffix(path)?;
    let path_and_query = match query {
        Some(query) => format!("{rewritten}?{query}"),
        None => rewritten,
    };
    let mut parts = uri.clone().into_parts();
    let Ok(parsed) = path_and_query.parse() else {
        return None;
    };
    parts.path_and_query = Some(parsed);
    let Ok(uri) = Uri::from_parts(parts) else {
        return None;
    };
    Some((uri, accept))
}

/// Rewrites `/api/v1/….<suffix>` before inner routing. No-op off that prefix.
pub async fn strip_suffix(mut req: Request, next: Next) -> Response {
    apply_suffix_rewrite(&mut req);
    next.run(req).await
}

fn apply_suffix_rewrite(req: &mut Request) {
    let Some((uri, accept)) = rewrite_uri(req.uri()) else {
        return;
    };
    *req.uri_mut() = uri;
    req.headers_mut()
        .insert(header::ACCEPT, HeaderValue::from_static(accept));
}
