//! Read credential slots from headers and the query string. Body sources are a later issue.

use std::borrow::Cow;
use std::net::IpAddr;

use axum::http::HeaderMap;
use axum::http::request::Parts;
#[cfg(test)]
use secrecy::ExposeSecret;
use secrecy::SecretString;
use t1scout_nightscout::legacy::Flag;

use crate::AppState;

/// Longest presented credential, in bytes. Longer values are unresolved before any lookup.
pub(crate) const MAX_CREDENTIAL_BYTES: usize = 4096;

/// One classified credential slot.
#[derive(Debug)]
pub(crate) enum Slot {
    Absent,
    Value(SecretString),
    Unresolved,
}

/// v1 `Authorization: Bearer` classification.
#[derive(Debug)]
pub(crate) enum BearerSlot {
    Absent,
    Empty,
    Value(SecretString),
    Unresolved,
}

/// v3 `Authorization` classification. Missing/malformed vs present-but-unusable.
#[derive(Debug)]
pub(crate) enum V3Header {
    Missing,
    Bad,
    Value(SecretString),
}

/// Credentials presented on a v1/v2 or v3 request.
#[derive(Debug)]
pub(crate) struct Presented {
    pub secret: Slot,
    pub bearer: BearerSlot,
    pub query_token: Slot,
    pub v3_header: V3Header,
}

impl Presented {
    pub(crate) fn v3_only(header: V3Header) -> Self {
        Self {
            secret: Slot::Absent,
            bearer: BearerSlot::Absent,
            query_token: Slot::Absent,
            v3_header: header,
        }
    }
}

/// Whether query `secret` is accepted. Flip to always `false` to drop the source.
pub(crate) fn query_secret_accepted(flags: &t1scout_nightscout::legacy::LegacyFlags) -> bool {
    flags.is_served(Flag::ApiSecretQuery)
}

pub(crate) fn read_v1(parts: &Parts, state: &AppState) -> Presented {
    let query = parts.uri.query().unwrap_or("");
    let (query_secret, query_token) = classify_query(query);
    let header_secret = classify_api_secret_header(&parts.headers);
    let secret = secret_slot(query_secret, header_secret, state, super::client_ip(parts));
    let bearer = classify_v1_bearer(&parts.headers);
    Presented {
        secret,
        bearer,
        query_token,
        v3_header: V3Header::Missing,
    }
}

pub(crate) fn read_v3(parts: &Parts) -> Presented {
    Presented::v3_only(classify_v3_authorization(&parts.headers))
}

fn secret_slot(query: Slot, header: Slot, state: &AppState, ip: Option<IpAddr>) -> Slot {
    let (slot, enabled, source) = if matches!(query, Slot::Absent) {
        (
            header,
            state.legacy_flags().is_served(Flag::ApiSecretHeader),
            Flag::ApiSecretHeader,
        )
    } else {
        (
            query,
            query_secret_accepted(state.legacy_flags()),
            Flag::ApiSecretQuery,
        )
    };
    match slot {
        Slot::Absent => Slot::Absent,
        other if enabled => other,
        _ => {
            // A polling client would repeat this on every request: warn once per source, address and
            // failed-authentication window, and log the rest at debug.
            let flag_id = source.info().id;
            if state.auth_failures.first_disabled_source(ip, source) {
                tracing::warn!(flag_id, "legacy credential source is disabled");
            } else {
                tracing::debug!(flag_id, "legacy credential source is disabled");
            }
            Slot::Unresolved
        }
    }
}

struct FamilyAcc<'a> {
    value: Option<Cow<'a, str>>,
    duplicate_or_array: bool,
}

impl FamilyAcc<'_> {
    fn new() -> Self {
        Self {
            value: None,
            duplicate_or_array: false,
        }
    }
}

fn classify_query(query: &str) -> (Slot, Slot) {
    let mut secret = FamilyAcc::new();
    let mut token = FamilyAcc::new();
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        let key = key.as_ref();
        let secret_kind = family_key(key, "secret");
        let token_kind = family_key(key, "token");
        if !matches!(secret_kind, KeyKind::Other) {
            accumulate_kind(&mut secret, secret_kind, value);
        } else if !matches!(token_kind, KeyKind::Other) {
            accumulate_kind(&mut token, token_kind, value);
        }
    }
    (finish_family(secret, true), finish_family(token, false))
}

fn accumulate_kind<'a>(acc: &mut FamilyAcc<'a>, kind: KeyKind, value: Cow<'a, str>) {
    if acc.duplicate_or_array {
        return;
    }
    match kind {
        KeyKind::Plain => {
            if acc.value.is_some() {
                acc.duplicate_or_array = true;
                acc.value = None;
            } else {
                acc.value = Some(value);
            }
        }
        KeyKind::Array => {
            acc.duplicate_or_array = true;
            acc.value = None;
        }
        KeyKind::Other => {}
    }
}

fn finish_family(acc: FamilyAcc<'_>, secret: bool) -> Slot {
    if acc.duplicate_or_array {
        return Slot::Unresolved;
    }
    let Some(value) = acc.value else {
        return Slot::Absent;
    };
    classify_value(value, secret)
}

#[derive(Clone, Copy)]
enum KeyKind {
    Plain,
    Array,
    Other,
}

fn family_key(key: &str, name: &str) -> KeyKind {
    if key == name {
        KeyKind::Plain
    } else if key.starts_with(name)
        && key.as_bytes().get(name.len()) == Some(&b'[')
        && key.ends_with(']')
        && key.len() > name.len() + 1
    {
        KeyKind::Array
    } else {
        KeyKind::Other
    }
}

fn classify_value(value: Cow<'_, str>, secret: bool) -> Slot {
    if value.is_empty() || (secret && value.as_ref() == "null") {
        Slot::Absent
    } else if value.len() > MAX_CREDENTIAL_BYTES {
        Slot::Unresolved
    } else {
        Slot::Value(SecretString::from(value.into_owned()))
    }
}

fn classify_api_secret_header(headers: &HeaderMap) -> Slot {
    let mut values = headers.get_all("api-secret").iter();
    let Some(first) = values.next() else {
        return Slot::Absent;
    };
    if values.next().is_some() {
        return Slot::Unresolved;
    }
    let Ok(text) = first.to_str() else {
        return Slot::Unresolved;
    };
    if !visible_ascii(text) {
        return Slot::Unresolved;
    }
    classify_value(Cow::Borrowed(text), true)
}

fn classify_v1_bearer(headers: &HeaderMap) -> BearerSlot {
    let mut values = headers.get_all(axum::http::header::AUTHORIZATION).iter();
    let Some(raw) = values.next() else {
        return BearerSlot::Absent;
    };
    if values.next().is_some() {
        return BearerSlot::Unresolved;
    }
    let Ok(text) = raw.to_str() else {
        return BearerSlot::Unresolved;
    };
    if !visible_ascii(text) {
        return BearerSlot::Unresolved;
    }
    let mut parts = text.split(' ');
    let scheme = parts.next();
    let value = parts.next();
    let extra = parts.next();
    if scheme != Some("Bearer") || extra.is_some() {
        return BearerSlot::Absent;
    }
    match value {
        None | Some("") => BearerSlot::Empty,
        Some(v) if v.len() > MAX_CREDENTIAL_BYTES => BearerSlot::Unresolved,
        Some(v) => BearerSlot::Value(SecretString::from(v.to_owned())),
    }
}

fn classify_v3_authorization(headers: &HeaderMap) -> V3Header {
    let mut values = headers.get_all(axum::http::header::AUTHORIZATION).iter();
    let Some(raw) = values.next() else {
        return V3Header::Missing;
    };
    if values.next().is_some() {
        return V3Header::Bad;
    }
    let Ok(text) = raw.to_str() else {
        return V3Header::Bad;
    };
    if !visible_ascii(text) {
        return V3Header::Bad;
    }
    let mut parts = text.split(' ');
    let scheme = parts.next();
    let value = parts.next();
    let extra = parts.next();
    let Some(scheme) = scheme else {
        return V3Header::Missing;
    };
    if extra.is_some() || !scheme.eq_ignore_ascii_case("bearer") {
        return V3Header::Missing;
    }
    match value {
        None | Some("") => V3Header::Missing,
        Some(v) if v.len() > MAX_CREDENTIAL_BYTES => V3Header::Bad,
        Some(v) => V3Header::Value(SecretString::from(v.to_owned())),
    }
}

fn visible_ascii(s: &str) -> bool {
    s.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// Query-parser view used by unit test 47. Never returns the raw credential in `Debug` of slots
/// that hold a value: callers inspect the classification only.
#[cfg(test)]
pub(crate) fn parse_query_for_test(query: &str, name: &str, secret: bool) -> Slot {
    let (secret_slot, token_slot) = classify_query(query);
    if name == "secret" && secret {
        secret_slot
    } else {
        token_slot
    }
}

#[cfg(test)]
pub(crate) fn slot_kind(slot: &Slot) -> &'static str {
    match slot {
        Slot::Absent => "absent",
        Slot::Value(_) => "value",
        Slot::Unresolved => "unresolved",
    }
}

#[cfg(test)]
pub(crate) fn slot_value(slot: &Slot) -> Option<String> {
    match slot {
        Slot::Value(v) => Some(v.expose_secret().to_owned()),
        _ => None,
    }
}
