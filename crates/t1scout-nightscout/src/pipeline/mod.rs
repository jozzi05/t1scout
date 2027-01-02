//! Compat write-pipeline helpers (ADR 0006 §3). Every Nightscout write, v1 and v3, goes through these steps:
//!
//! 1. **Parse**: [`parse::parse_body`] (body-parser's strict rules, duplicate keys keep their first position and take
//!    the last value, at most [`parse::MAX_BODY_VALUES`] values per body, document depth checked while parsing).
//!    The caller then checks the shape (v1-query-101, v3-common-012) and splits a v1 array into documents.
//! 2. **Caps** per document: [`caps::check_document`] (depth, objects, properties; ADR §7). Then **sanitise**
//!    markup-bearing string leaves: [`sanitise::purify_document`] with one [`sanitise::MarkupBudget`] per request
//!    body. `settings` and migration skip sanitising.
//! 3. **Normalise** (#126+): `Map::shift_remove` only; clippy bans `Map::remove` (it reorders keys).
//! 4. **Validate** v3 input (#126+) with the spec's verbatim messages.
//! 5. **Deserialise**: [`error::deserialize_document`] into the DTO; the error names the field path.
//!    Then [`extra::Extra::check`] for the unknown fields of each modelled level.
//!    `Extra::check` (and the device-status `Original::check`) drop `token` and `secret` first (KD-97): the one
//!    step every stored record goes through, v1 and v3 writes and imports alike, so a body credential is never
//!    stored. An importer builds the same types and inherits it.
//! 6. **Map errors**: [`error::PipelineError::v1_body`] / [`error::PipelineError::v3_body`].
//! 7. **Convert** (#126+): `TryFrom<Dto>` into the core input.
//!
//! # Contract for #126
//!
//! - **Order**: permission check → `Content-Type` charset check → decompression → 16 MiB limit on the decompressed
//!   bytes (body-parser limits the inflated body: raw-body 2.5.3 `index.js:259` counts the bytes of the stream
//!   body-parser 1.20.6 inflates in `lib/read.js:165-175`) → `parse_body`. Nightscout parses before authenticating
//!   (v3-common-010/011), so an unauthenticated malformed body gets 400/500 there and 401 here: a known difference
//!   #126 records in ADR 0006 §8 and the specs.
//! - **Charset**: a `Content-Type` `charset` other than absent or `utf-8` answers 415, as body-parser does for
//!   charsets it doesn't take (`lib/types/json.js:130-139`). body-parser also accepts `utf-16`; #126 records UTF-16
//!   bodies as a known difference.
//! - **Off the async runtime**: steps 1-7 are CPU-heavy (a 16 MiB body takes about 200 ms to parse and 60 ms to
//!   drop). #126 runs them, from `parse_body` through `TryFrom<Dto>` and including dropping the `Value`, inside ONE
//!   `tokio::task::spawn_blocking`: only the owned `Bytes` move in, only the typed inputs or a `PipelineError` come
//!   out. These functions stay synchronous.
//! - **v3 step 4 before step 5**: a wrong-typed `utcOffset` must fail v3 validation with the verbatim message AAPS
//!   compares (v3-common-063), never reach `deserialize_document`'s `bad value in field utcOffset`.
//! - **Logging**: a `PipelineError` (paths and level names hold client text such as store names) is logged only at
//!   `debug`, formatted with `{:?}` (escapes control characters); bodies reach the client only through
//!   `v1_body`/`v3_body`, wrapped by one `IntoResponse` per API.
//! - **`Extra`**: writers take `&Extra` and bind `as_text()` to `jsonb(?)`; the batch path never clones it (it isn't
//!   `Clone`).

pub(crate) mod caps;
pub(crate) mod error;
pub(crate) use error::PipelineError;
pub(crate) mod extra;
pub(crate) mod field;
pub(crate) mod parse;
pub(crate) mod sanitise;

/// Documents per v1 write array (v1-query-101). The store's write cap is at least this large.
pub(crate) const MAX_V1_WRITE_DOCUMENTS: usize = 10_000;
const _: () = assert!(MAX_V1_WRITE_DOCUMENTS <= t1scout_core::entries::MAX_WRITE_ENTRIES);
const _: () = assert!(MAX_V1_WRITE_DOCUMENTS <= t1scout_core::profile::MAX_WRITE_PROFILES);
const _: () = assert!(MAX_V1_WRITE_DOCUMENTS <= t1scout_core::devicestatus::MAX_WRITE_DEVICESTATUS);
