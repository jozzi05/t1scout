#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use axum::body::to_bytes;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use t1scout_core::glucose::{Glucose, GlucoseUnit};
use t1scout_core::number::FiniteF64;
use t1scout_core::time::EpochMillis;

use super::*;

/// 2026-01-15T08:00:00.000Z (generated).
const NOW: i64 = 1_768_464_000_000;

fn negotiate(accept: &str) -> StatusFormat {
    negotiate_status(Some(&HeaderValue::from_str(accept).expect("header")))
}

const HTML: StatusFormat = StatusFormat::Plain(PlainStatus::Html);
const TEXT: StatusFormat = StatusFormat::Plain(PlainStatus::Text);
const NOT_ACCEPTABLE: StatusFormat = StatusFormat::Plain(PlainStatus::NotAcceptable);
const JSON_DOC: StatusFormat = StatusFormat::Document(DocumentFormat::Json);
const JS_DOC: StatusFormat = StatusFormat::Document(DocumentFormat::Js);

fn glucose(value: f64, unit: GlucoseUnit) -> Glucose {
    Glucose::new(FiniteF64::try_from(value).expect("finite"), unit).expect("glucose")
}

fn site(units: GlucoseUnit) -> StatusSite {
    StatusSite {
        units,
        thresholds: None,
        title: None,
    }
}

fn with_thresholds(units: GlucoseUnit, values: [f64; 4]) -> StatusSite {
    let [high, top, bottom, low] = values.map(|value| glucose(value, units));
    StatusSite {
        units,
        thresholds: Some(Thresholds {
            high,
            target_top: top,
            target_bottom: bottom,
            low,
        }),
        title: None,
    }
}

const FACTS: StatusFacts = StatusFacts {
    api_enabled: true,
    careportal: false,
    public_read: false,
};

fn doc(site: &StatusSite, facts: StatusFacts) -> Value {
    serde_json::to_value(document(site, facts, EpochMillis::new(NOW))).expect("document")
}

fn settings_of(site: &StatusSite) -> Value {
    doc(site, FACTS)["settings"].clone()
}

fn thresholds_of(site: &StatusSite) -> Value {
    settings_of(site)["thresholds"].clone()
}

async fn parts(response: Response) -> (StatusCode, String, Option<String>, Vec<u8>) {
    let status = response.status();
    let header_of = |name| {
        response
            .headers()
            .get(name)
            .and_then(|value: &HeaderValue| value.to_str().ok())
            .map(str::to_owned)
    };
    let content_type = header_of(header::CONTENT_TYPE).unwrap_or_default();
    let vary = header_of(header::VARY);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body")
        .to_vec();
    (status, content_type, vary, body)
}

// Negotiation (v1-status-001).

#[test]
fn no_accept_is_html() {
    assert_eq!(negotiate_status(None), HTML);
}

#[test]
fn empty_accept_is_html() {
    assert_eq!(negotiate(""), HTML);
}

#[test]
fn star_is_html() {
    assert_eq!(negotiate("*/*"), HTML);
}

#[test]
fn text_star_is_html() {
    assert_eq!(negotiate("text/*"), HTML);
}

#[test]
fn json_accept_is_json() {
    assert_eq!(negotiate("application/json"), JSON_DOC);
}

#[test]
fn json_preferred_over_html_by_q_is_json() {
    assert_eq!(negotiate("application/json, text/html;q=0.5"), JSON_DOC);
}

#[test]
fn html_and_json_equal_q_picks_first_listed() {
    assert_eq!(negotiate("text/html, application/json"), HTML);
}

#[test]
fn text_plain_is_text() {
    assert_eq!(negotiate("text/plain"), TEXT);
}

#[test]
fn application_javascript_is_js() {
    assert_eq!(negotiate("application/javascript"), JS_DOC);
}

#[test]
fn text_javascript_is_not_acceptable() {
    assert_eq!(negotiate("text/javascript"), NOT_ACCEPTABLE);
}

#[test]
fn image_png_is_not_acceptable() {
    assert_eq!(negotiate("image/png"), NOT_ACCEPTABLE);
}

#[test]
fn image_svg_is_not_acceptable() {
    assert_eq!(negotiate("image/svg+xml"), NOT_ACCEPTABLE);
}

#[test]
fn image_png_preferred_over_html_is_not_acceptable() {
    assert_eq!(negotiate("image/png, text/html;q=0.5"), NOT_ACCEPTABLE);
}

#[test]
fn image_star_is_not_acceptable() {
    assert_eq!(negotiate("image/*, */*;q=0.1"), NOT_ACCEPTABLE);
}

#[test]
fn csv_is_not_acceptable() {
    assert_eq!(negotiate("text/csv"), NOT_ACCEPTABLE);
}

#[test]
fn xml_is_not_acceptable() {
    assert_eq!(negotiate("application/xml"), NOT_ACCEPTABLE);
}

#[test]
fn unparsable_accept_is_not_acceptable() {
    assert_eq!(negotiate("application/json, ;;"), NOT_ACCEPTABLE);
}

// Document (v1-status-010…019).

#[test]
fn document_has_nightscout_keys_in_order() {
    let value = doc(&site(GlucoseUnit::MgDl), FACTS);
    let keys: Vec<&str> = value
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "status",
            "name",
            "version",
            "serverTime",
            "serverTimeEpoch",
            "apiEnabled",
            "careportalEnabled",
            "boluscalcEnabled",
            "settings",
            "extendedSettings",
            "authorized",
            "runtimeState",
        ]
    );
    assert_eq!(value["status"], "ok");
    assert_eq!(value["name"], "nightscout");
    assert_eq!(value["version"], "15.0.9");
}

#[test]
fn server_time_and_epoch_are_one_instant() {
    let value = doc(&site(GlucoseUnit::MgDl), FACTS);
    assert_eq!(value["serverTime"], "2026-01-15T08:00:00.000Z");
    assert_eq!(value["serverTimeEpoch"], NOW);
}

#[test]
fn settings_match_nightscout_defaults_on_a_mgdl_site() {
    // The recorded pinned Nightscout settings, with t1scout's `authDefaultRoles`, `insecureUseHttp` and `enable`.
    let expected: Value = serde_json::from_str(r#"{
        "units": "mg/dl", "timeFormat": 12, "dayStart": 7, "dayEnd": 21, "nightMode": false, "editMode": true,
        "showRawbg": "never", "customTitle": "Nightscout", "theme": "default", "alarmUrgentHigh": true,
        "alarmUrgentHighMins": [30, 60, 90, 120], "alarmHigh": true, "alarmHighMins": [30, 60, 90, 120],
        "alarmLow": true, "alarmLowMins": [15, 30, 45, 60], "alarmUrgentLow": true,
        "alarmUrgentLowMins": [15, 30, 45], "alarmUrgentMins": [30, 60, 90, 120],
        "alarmWarnMins": [30, 60, 90, 120], "alarmTimeagoWarn": true, "alarmTimeagoWarnMins": 15,
        "alarmTimeagoUrgent": true, "alarmTimeagoUrgentMins": 30, "alarmPumpBatteryLow": false,
        "language": "en", "scaleY": "log", "showPlugins": "dbsize delta direction upbat", "showForecast": "ar2",
        "focusHours": 3, "heartbeat": 60, "baseURL": "", "authDefaultRoles": "denied",
        "thresholds": {"bgHigh": 260, "bgTargetTop": 180, "bgTargetBottom": 80, "bgLow": 55},
        "insecureUseHttp": false, "secureHstsHeader": true, "secureHstsHeaderIncludeSubdomains": false,
        "secureHstsHeaderPreload": false, "secureCsp": false, "deNormalizeDates": false, "showClockDelta": false,
        "showClockLastTime": false, "frameUrl1": "", "frameUrl2": "", "frameUrl3": "", "frameUrl4": "",
        "frameUrl5": "", "frameUrl6": "", "frameUrl7": "", "frameUrl8": "", "frameName1": "", "frameName2": "",
        "frameName3": "", "frameName4": "", "frameName5": "", "frameName6": "", "frameName7": "",
        "frameName8": "", "authFailDelay": 5000, "adminNotifiesEnabled": true,
        "authenticationPromptOnLoad": false,
        "DEFAULT_FEATURES": ["bgnow", "delta", "direction", "timeago", "devicestatus", "upbat", "errorcodes",
            "profile", "bolus", "dbsize", "runtimestate", "basal", "careportal"],
        "alarmTypes": ["predict"],
        "enable": ["cors", "bgnow", "delta", "direction", "timeago", "devicestatus", "upbat", "errorcodes",
            "profile", "bolus", "dbsize", "runtimestate", "basal", "ar2"]
    }"#)
    .expect("expected settings");
    let settings = settings_of(&site(GlucoseUnit::MgDl));
    assert_eq!(settings, expected);
    let keys = |value: &Value| -> Vec<String> {
        value.as_object().expect("object").keys().cloned().collect()
    };
    assert_eq!(keys(&settings), keys(&expected), "key order");
}

#[test]
fn mgdl_site_reports_mg_dl() {
    assert_eq!(settings_of(&site(GlucoseUnit::MgDl))["units"], "mg/dl");
}

#[test]
fn mmol_site_reports_mmol() {
    assert_eq!(settings_of(&site(GlucoseUnit::MmolL))["units"], "mmol");
}

#[test]
fn absent_thresholds_are_nightscout_defaults_on_a_mmol_site() {
    assert_eq!(
        thresholds_of(&site(GlucoseUnit::MmolL)),
        json!({"bgHigh": 260, "bgTargetTop": 180, "bgTargetBottom": 80, "bgLow": 55})
    );
}

#[test]
fn mmol_thresholds_are_converted_to_mgdl_and_rounded() {
    let site = with_thresholds(GlucoseUnit::MmolL, [14.0, 10.0, 4.4, 3.0]);
    assert_eq!(
        thresholds_of(&site),
        json!({"bgHigh": 252, "bgTargetTop": 180, "bgTargetBottom": 79, "bgLow": 54})
    );
}

#[test]
fn mgdl_thresholds_are_passed_through() {
    let site = with_thresholds(GlucoseUnit::MgDl, [250.0, 170.0, 75.5, 60.0]);
    assert_eq!(
        thresholds_of(&site),
        json!({"bgHigh": 250, "bgTargetTop": 170, "bgTargetBottom": 75.5, "bgLow": 60})
    );
}

#[test]
fn threshold_out_of_range_reports_its_default() {
    let site = with_thresholds(GlucoseUnit::MgDl, [5000.0, 170.0, 0.0, 60.0]);
    assert_eq!(
        thresholds_of(&site),
        json!({"bgHigh": 260, "bgTargetTop": 170, "bgTargetBottom": 80, "bgLow": 60})
    );
}

#[test]
fn target_bottom_at_or_over_top_moves_below_top() {
    let site = with_thresholds(GlucoseUnit::MgDl, [260.0, 150.0, 150.0, 55.0]);
    assert_eq!(thresholds_of(&site)["bgTargetBottom"], 149);
}

#[test]
fn low_at_or_over_bottom_moves_below_bottom() {
    let site = with_thresholds(GlucoseUnit::MgDl, [260.0, 180.0, 80.0, 90.0]);
    assert_eq!(thresholds_of(&site)["bgLow"], 79);
}

#[test]
fn high_at_or_under_top_moves_over_top() {
    let site = with_thresholds(GlucoseUnit::MgDl, [170.0, 180.0, 80.0, 55.0]);
    assert_eq!(thresholds_of(&site)["bgHigh"], 181);
}

#[test]
fn title_absent_is_nightscout() {
    assert_eq!(
        settings_of(&site(GlucoseUnit::MgDl))["customTitle"],
        "Nightscout"
    );
}

#[test]
fn title_is_reported() {
    let site = StatusSite {
        title: Some("Synthetic Site".to_owned()),
        ..site(GlucoseUnit::MgDl)
    };
    assert_eq!(settings_of(&site)["customTitle"], "Synthetic Site");
}

#[test]
fn public_read_reports_readable() {
    let facts = StatusFacts {
        public_read: true,
        ..FACTS
    };
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), facts)["settings"]["authDefaultRoles"],
        "readable"
    );
}

#[test]
fn no_public_read_reports_denied() {
    assert_eq!(
        settings_of(&site(GlucoseUnit::MgDl))["authDefaultRoles"],
        "denied"
    );
}

#[test]
fn api_enabled_follows_facts() {
    let facts = StatusFacts {
        api_enabled: false,
        ..FACTS
    };
    assert_eq!(doc(&site(GlucoseUnit::MgDl), facts)["apiEnabled"], false);
    assert_eq!(doc(&site(GlucoseUnit::MgDl), FACTS)["apiEnabled"], true);
}

#[test]
fn careportal_needs_api_and_capability() {
    let both = StatusFacts {
        careportal: true,
        ..FACTS
    };
    let value = doc(&site(GlucoseUnit::MgDl), both);
    assert_eq!(value["careportalEnabled"], true);
    assert!(
        value["settings"]["enable"]
            .as_array()
            .expect("enable")
            .contains(&json!("careportal"))
    );
    let no_api = StatusFacts {
        api_enabled: false,
        ..both
    };
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), no_api)["careportalEnabled"],
        false
    );
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), FACTS)["careportalEnabled"],
        false
    );
}

#[test]
fn boluscalc_is_false() {
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), FACTS)["boluscalcEnabled"],
        false
    );
}

#[test]
fn show_plugins_ends_with_delta_direction_upbat() {
    let settings = settings_of(&site(GlucoseUnit::MgDl));
    let plugins = settings["showPlugins"].as_str().expect("string");
    assert!(plugins.ends_with(" delta direction upbat"));
}

#[test]
fn authorized_is_null() {
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), FACTS)["authorized"],
        Value::Null
    );
}

#[test]
fn runtime_state_is_loaded() {
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), FACTS)["runtimeState"],
        "loaded"
    );
}

#[test]
fn extended_settings_is_devicestatus_defaults() {
    assert_eq!(
        doc(&site(GlucoseUnit::MgDl), FACTS)["extendedSettings"],
        json!({"devicestatus": {"advanced": true, "days": 1}})
    );
}

// Responses (v1-status-001…004).

#[tokio::test]
async fn html_response_body_and_headers() {
    let (status, content_type, vary, body) = parts(PlainStatus::Html.into_response()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "text/html; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    assert_eq!(body, b"<h1>STATUS OK</h1>");
}

#[tokio::test]
async fn text_response() {
    let (status, content_type, vary, body) = parts(PlainStatus::Text.into_response()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "text/plain; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    assert_eq!(body, b"STATUS OK");
}

#[tokio::test]
async fn not_acceptable_is_406_text() {
    let (status, content_type, vary, body) =
        parts(PlainStatus::NotAcceptable.into_response()).await;
    assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(content_type, "text/plain; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    assert_eq!(body, b"406 Not Acceptable\n");
}

#[tokio::test]
async fn json_response_is_the_document() {
    let site = site(GlucoseUnit::MmolL);
    let response = document_response(DocumentFormat::Json, &site, FACTS, EpochMillis::new(NOW));
    let (status, content_type, vary, body) = parts(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    let value: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(value, doc(&site, FACTS));
}

#[tokio::test]
async fn js_response_wraps_json() {
    let site = site(GlucoseUnit::MmolL);
    let response = document_response(DocumentFormat::Js, &site, FACTS, EpochMillis::new(NOW));
    let (status, content_type, vary, body) = parts(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "application/javascript; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    let text = String::from_utf8(body).expect("utf-8");
    let json = text
        .strip_prefix("this.serverSettings = ")
        .and_then(|rest| rest.strip_suffix(" ;"))
        .expect("script wrapper");
    let value: Value = serde_json::from_str(json).expect("json");
    assert_eq!(value, doc(&site, FACTS));
}

#[tokio::test]
async fn site_settings_missing_is_503_json() {
    let (status, content_type, vary, body) = parts(site_settings_missing()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(vary.as_deref(), Some("accept"));
    let value: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(
        value,
        json!({"status": 503, "message": "Service Unavailable", "description": "Site settings are not set"})
    );
}
