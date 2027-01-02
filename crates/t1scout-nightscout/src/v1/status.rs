//! v1 `status` (docs/api/v1/status.md): `Accept` negotiation, the JSON document and the answers.
//!
//! Nightscout answers with `res.format` in the order html, png, svg, js, text, json (`lib/api/status.js`). t1scout
//! keeps that order, answers the badge formats with 406 instead of a redirect to a third-party host, and never fills
//! `authorized`. Site values (units, thresholds, title) come in as [`StatusSite`]; the caller answers
//! [`site_settings_missing`] while the site has no units, because no unit may be assumed.

use std::str::FromStr;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use headers_accept::Accept;
use mediatype::MediaType;
use mediatype::names::{APPLICATION, HTML, IMAGE, JAVASCRIPT, JSON, PLAIN, PNG, SVG, TEXT, XML};
use serde::Serialize;
use serde_json::{Map, Value, json};
use t1scout_core::glucose::{Glucose, GlucoseUnit};
use t1scout_core::number::FiniteF64;
use t1scout_core::time::EpochMillis;

use super::JSON_CONTENT_TYPE;
use crate::doc::{iso_utc, json_real};

/// The Nightscout release whose API t1scout implements (ADR 0002). xDrip+ refuses `0.6` to `0.8`.
pub const NIGHTSCOUT_VERSION: &str = "15.0.9";

const HTML_CONTENT_TYPE: &str = "text/html; charset=utf-8";
const TEXT_CONTENT_TYPE: &str = "text/plain; charset=utf-8";
const JS_CONTENT_TYPE: &str = "application/javascript; charset=utf-8";

/// Site values `status` reports. Placeholder shape that the stored site settings (#173) map into.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusSite {
    pub units: GlucoseUnit,
    pub thresholds: Option<Thresholds>,
    pub title: Option<String>,
}

/// Site alarm thresholds, each in the unit it was set in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub high: Glucose,
    pub target_top: Glucose,
    pub target_bottom: Glucose,
    pub low: Glucose,
}

/// Server facts that are not site settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusFacts {
    /// A served legacy flag accepts v1 writes.
    pub api_enabled: bool,
    /// A served legacy flag creates treatments.
    pub careportal: bool,
    /// Requests without a credential get the public-read role.
    pub public_read: bool,
}

/// The chosen answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFormat {
    Plain(PlainStatus),
    Document(DocumentFormat),
}

/// Answers that do not carry the settings document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlainStatus {
    Html,
    Text,
    /// No acceptable type, and the badge formats (Nightscout redirects those to `img.shields.io`).
    NotAcceptable,
}

/// Answers that carry the settings document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentFormat {
    Json,
    Js,
}

const TEXT_HTML: MediaType<'static> = MediaType::new(TEXT, HTML);
const IMAGE_PNG: MediaType<'static> = MediaType::new(IMAGE, PNG);
const IMAGE_SVG: MediaType<'static> = MediaType::from_parts(IMAGE, SVG, Some(XML), &[]);
const APPLICATION_JAVASCRIPT: MediaType<'static> = MediaType::new(APPLICATION, JAVASCRIPT);
const TEXT_PLAIN: MediaType<'static> = MediaType::new(TEXT, PLAIN);
const APPLICATION_JSON: MediaType<'static> = MediaType::new(APPLICATION, JSON);

/// Nightscout's `res.format` order for status.
const CANDIDATES: &[MediaType<'static>] = &[
    TEXT_HTML,
    IMAGE_PNG,
    IMAGE_SVG,
    APPLICATION_JAVASCRIPT,
    TEXT_PLAIN,
    APPLICATION_JSON,
];

/// Missing or empty `Accept` → Html (Express picks the first type). An unparsable header or no match → 406; a
/// badge pick → 406.
pub fn negotiate_status(accept: Option<&HeaderValue>) -> StatusFormat {
    let Some(value) = accept else {
        return StatusFormat::Plain(PlainStatus::Html);
    };
    let Ok(text) = value.to_str() else {
        return StatusFormat::Plain(PlainStatus::NotAcceptable);
    };
    if text.trim().is_empty() {
        return StatusFormat::Plain(PlainStatus::Html);
    }
    let Ok(parsed) = Accept::from_str(text) else {
        return StatusFormat::Plain(PlainStatus::NotAcceptable);
    };
    match parsed.negotiate(CANDIDATES) {
        Some(chosen) if *chosen == TEXT_HTML => StatusFormat::Plain(PlainStatus::Html),
        Some(chosen) if *chosen == APPLICATION_JAVASCRIPT => {
            StatusFormat::Document(DocumentFormat::Js)
        }
        Some(chosen) if *chosen == TEXT_PLAIN => StatusFormat::Plain(PlainStatus::Text),
        Some(chosen) if *chosen == APPLICATION_JSON => StatusFormat::Document(DocumentFormat::Json),
        Some(_) | None => StatusFormat::Plain(PlainStatus::NotAcceptable),
    }
}

fn vary_accept() -> (header::HeaderName, HeaderValue) {
    (header::VARY, HeaderValue::from_static("accept"))
}

impl IntoResponse for PlainStatus {
    fn into_response(self) -> Response {
        let (status, content_type, body) = match self {
            Self::Html => (StatusCode::OK, HTML_CONTENT_TYPE, "<h1>STATUS OK</h1>"),
            Self::Text => (StatusCode::OK, TEXT_CONTENT_TYPE, "STATUS OK"),
            Self::NotAcceptable => (
                StatusCode::NOT_ACCEPTABLE,
                TEXT_CONTENT_TYPE,
                "406 Not Acceptable\n",
            ),
        };
        (
            status,
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
                vary_accept(),
            ],
            body,
        )
            .into_response()
    }
}

/// JSON or JS answer with the settings document.
pub fn document_response(
    format: DocumentFormat,
    site: &StatusSite,
    facts: StatusFacts,
    now: EpochMillis,
) -> Response {
    let json = match serde_json::to_vec(&document(site, facts, now)) {
        Ok(json) => json,
        Err(err) => {
            tracing::error!("status document could not be serialised");
            return super::V1Error::Internal(Box::new(err)).into_response();
        }
    };
    let (content_type, body) = match format {
        DocumentFormat::Json => (JSON_CONTENT_TYPE, json),
        DocumentFormat::Js => {
            let mut body = b"this.serverSettings = ".to_vec();
            body.extend_from_slice(&json);
            body.extend_from_slice(b" ;");
            (JS_CONTENT_TYPE, body)
        }
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            vary_accept(),
        ],
        body,
    )
        .into_response()
}

/// 503 for the JSON and JS variants while the site's units are not set. `sendJSONStatus` shape.
pub fn site_settings_missing() -> Response {
    let body = json!({
        "status": 503,
        "message": "Service Unavailable",
        "description": "Site settings are not set",
    });
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(JSON_CONTENT_TYPE),
            ),
            vary_accept(),
        ],
        body.to_string(),
    )
        .into_response()
}

/// Top-level keys in Nightscout's order (`lib/api/status.js:24-37`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusDocument {
    status: &'static str,
    name: &'static str,
    version: &'static str,
    server_time: String,
    server_time_epoch: i64,
    api_enabled: bool,
    careportal_enabled: bool,
    boluscalc_enabled: bool,
    settings: Value,
    extended_settings: Value,
    /// Always `null`: status does not mint a JWT.
    authorized: Option<()>,
    runtime_state: &'static str,
}

fn document(site: &StatusSite, facts: StatusFacts, now: EpochMillis) -> StatusDocument {
    StatusDocument {
        status: "ok",
        name: "nightscout",
        version: NIGHTSCOUT_VERSION,
        server_time: iso_utc(now.get()),
        server_time_epoch: now.get(),
        api_enabled: facts.api_enabled,
        careportal_enabled: facts.api_enabled && facts.careportal,
        boluscalc_enabled: false,
        settings: settings(site, facts),
        extended_settings: json!({"devicestatus": {"advanced": true, "days": 1}}),
        authorized: None,
        runtime_state: "loaded",
    }
}

/// Nightscout's spellings (`DISPLAY_UNITS`); clients test for `mmol`.
fn units(unit: GlucoseUnit) -> &'static str {
    match unit {
        GlucoseUnit::MgDl => "mg/dl",
        GlucoseUnit::MmolL => "mmol",
    }
}

/// Nightscout's default feature list (`lib/settings.js`).
const DEFAULT_FEATURES: [&str; 13] = [
    "bgnow",
    "delta",
    "direction",
    "timeago",
    "devicestatus",
    "upbat",
    "errorcodes",
    "profile",
    "bolus",
    "dbsize",
    "runtimestate",
    "basal",
    "careportal",
];

/// `cors` (always on in t1scout), the default features, `ar2`; `careportal` only when a served flag creates treatments.
fn enable(careportal: bool) -> Vec<&'static str> {
    std::iter::once("cors")
        .chain(
            DEFAULT_FEATURES
                .into_iter()
                .filter(move |feature| careportal || *feature != "careportal"),
        )
        .chain(std::iter::once("ar2"))
        .collect()
}

/// Keys and defaults of `lib/settings.js:7-75` (v1-status-030) with t1scout's site values.
fn settings(site: &StatusSite, facts: StatusFacts) -> Value {
    let [bg_high, bg_target_top, bg_target_bottom, bg_low] = thresholds(site.thresholds);
    let title = site.title.as_deref().unwrap_or("Nightscout");
    let auth_default_roles = if facts.public_read {
        "readable"
    } else {
        "denied"
    };
    // Three literals, because one `json!` with all the keys exceeds the macro's recursion limit. Each part is an
    // object literal, so the `if let` below never skips one.
    let parts = [
        json!({
            "units": units(site.units),
            "timeFormat": 12,
            "dayStart": 7,
            "dayEnd": 21,
            "nightMode": false,
            "editMode": true,
            "showRawbg": "never",
            "customTitle": title,
            "theme": "default",
            "alarmUrgentHigh": true,
            "alarmUrgentHighMins": [30, 60, 90, 120],
            "alarmHigh": true,
            "alarmHighMins": [30, 60, 90, 120],
            "alarmLow": true,
            "alarmLowMins": [15, 30, 45, 60],
            "alarmUrgentLow": true,
            "alarmUrgentLowMins": [15, 30, 45],
            "alarmUrgentMins": [30, 60, 90, 120],
            "alarmWarnMins": [30, 60, 90, 120],
            "alarmTimeagoWarn": true,
            "alarmTimeagoWarnMins": 15,
            "alarmTimeagoUrgent": true,
            "alarmTimeagoUrgentMins": 30,
            "alarmPumpBatteryLow": false,
            "language": "en",
            "scaleY": "log",
            "showPlugins": "dbsize delta direction upbat",
            "showForecast": "ar2",
            "focusHours": 3,
            "heartbeat": 60,
        }),
        json!({
            "baseURL": "",
            "authDefaultRoles": auth_default_roles,
            "thresholds": {
                "bgHigh": bg_high,
                "bgTargetTop": bg_target_top,
                "bgTargetBottom": bg_target_bottom,
                "bgLow": bg_low,
            },
            "insecureUseHttp": false,
            "secureHstsHeader": true,
            "secureHstsHeaderIncludeSubdomains": false,
            "secureHstsHeaderPreload": false,
            "secureCsp": false,
            "deNormalizeDates": false,
            "showClockDelta": false,
            "showClockLastTime": false,
        }),
        json!({
            "frameUrl1": "", "frameUrl2": "", "frameUrl3": "", "frameUrl4": "",
            "frameUrl5": "", "frameUrl6": "", "frameUrl7": "", "frameUrl8": "",
            "frameName1": "", "frameName2": "", "frameName3": "", "frameName4": "",
            "frameName5": "", "frameName6": "", "frameName7": "", "frameName8": "",
            "authFailDelay": 5000,
            "adminNotifiesEnabled": true,
            "authenticationPromptOnLoad": false,
            "DEFAULT_FEATURES": DEFAULT_FEATURES,
            "alarmTypes": ["predict"],
            "enable": enable(facts.careportal),
        }),
    ];
    let mut settings = Map::new();
    for part in parts {
        if let Value::Object(part) = part {
            settings.extend(part);
        }
    }
    Value::Object(settings)
}

/// Nightscout's defaults, in mg/dL on every site (v1-status-033).
const DEFAULT_THRESHOLDS: [f64; 4] = [260.0, 180.0, 80.0, 55.0];

/// A threshold outside this mg/dL range is not a usable alarm level; its default is reported instead.
const THRESHOLD_RANGE_MGDL: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

/// `[bgHigh, bgTargetTop, bgTargetBottom, bgLow]` in mg/dL: mmol/L values converted and rounded (mg/dL values as
/// set, as Nightscout does), then put in order (v1-status-034).
fn thresholds(set: Option<Thresholds>) -> [Value; 4] {
    let mut mgdl = DEFAULT_THRESHOLDS;
    if let Some(set) = set {
        for (slot, value) in
            mgdl.iter_mut()
                .zip([set.high, set.target_top, set.target_bottom, set.low])
        {
            let converted = match value.unit() {
                GlucoseUnit::MgDl => value.value().get(),
                GlucoseUnit::MmolL => value.to_mgdl().get().round(),
            };
            if THRESHOLD_RANGE_MGDL.contains(&converted) {
                *slot = converted;
            }
        }
    }
    // Finite: the range check and the ±1 order steps keep every value finite.
    ordered(mgdl).map(|value| FiniteF64::try_from(value).map_or(Value::Null, json_real))
}

/// `verifyThresholds` (`lib/settings.js:309-332`), rule by rule.
fn ordered([mut high, mut top, mut bottom, mut low]: [f64; 4]) -> [f64; 4] {
    if bottom >= top {
        bottom = top - 1.0;
    }
    if top <= bottom {
        top = bottom + 1.0;
    }
    if low >= bottom {
        low = bottom - 1.0;
    }
    if high <= top {
        high = top + 1.0;
    }
    [high, top, bottom, low]
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
