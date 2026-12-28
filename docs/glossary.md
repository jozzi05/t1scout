# Glossary

Terms used in the t1scout code, docs and issues. Field and setting names are written as Nightscout spells them.
When a spec in [api/](api/README.md) defines a term more precisely, the spec wins.

## Diabetes and devices

| Term | Meaning |
|---|---|
| **BG** | Blood glucose. |
| **CGM** | Continuous glucose monitor: a sensor that reports glucose every 1–5 minutes. |
| **SGV** | Sensor glucose value: one CGM reading. Stored as an `sgv` entry, always in mg/dL. |
| **MBG** | Meter blood glucose: a fingerstick reading. Stored as an `mbg` entry. |
| **Calibration** | Values used to correct CGM raw data against a meter reading. Stored as a `cal` entry. |
| **mg/dL, mmol/L** | Glucose units. 1 mmol/L ≈ 18.02 mg/dL. Nightscout and t1scout convert with 18.01559. Nightscout stores mg/dL and converts for display; a profile's `units` says which unit its targets and sensitivities use. |
| **Direction, trend** | The arrow for how fast glucose is changing (`Flat`, `FortyFiveUp`, `SingleUp`, `DoubleUp`, …). |
| **Delta** | Change between the last two readings. |
| **Bolus** | A single insulin dose, for a meal or a correction. |
| **Basal** | Background insulin. A pump delivers it as a rate (U/h) that follows the profile's schedule. |
| **Temp basal** | A temporary basal rate for a set duration, set by hand or by a closed loop. |
| **IOB** | Insulin on board: insulin given but not yet absorbed. |
| **COB** | Carbs on board: carbohydrates eaten but not yet absorbed. |
| **DIA** | Duration of insulin action, in hours. |
| **ISF, sensitivity** | How much one unit of insulin lowers glucose (`sens` in a profile). |
| **Carb ratio, IC** | Grams of carbohydrate covered by one unit of insulin (`carbratio` in a profile). |
| **Target range** | The glucose range the user aims for (`target_low`, `target_high`). |
| **Closed loop, APS** | An artificial pancreas system: software that adjusts insulin delivery from CGM data (AAPS, Loop, Trio, OpenAPS). |
| **Override** | A temporary change to loop settings, e.g. for exercise. |
| **Uploader** | A phone or app that sends CGM, pump or loop data to the server. |
| **Follower** | An app or device that only reads data, e.g. a parent's phone or a watch. |
| **CAGE, SAGE, IAGE, BAGE** | Cannula, sensor, insulin and pump battery age: time since the last change, from treatments. |

## Nightscout data

| Term | Meaning |
|---|---|
| **Nightscout** | The open-source CGM data server (`nightscout/cgm-remote-monitor`) that t1scout replaces. |
| **Collection** | A kind of stored document: `entries`, `treatments`, `devicestatus`, `profile`, `food`, `settings`. Named after the MongoDB collections Nightscout uses. |
| **Entry** | A glucose record: `sgv`, `mbg` or `cal`. |
| **Treatment** | A care event: bolus, carbs, temp basal, note, site change, override, profile switch, … Its kind is in `eventType`. |
| **Careportal** | Nightscout's form and plugin for entering treatments by hand. |
| **Device status** | A status snapshot from an uploader, pump or loop: battery, reservoir, IOB, COB, predictions. |
| **Profile** | Therapy settings: basal schedule, carb ratio, sensitivity, targets, DIA. A profile document is a **set** of named profiles (`store`) plus `defaultProfile`. |
| **Profile switch** | A treatment that changes the active profile, sometimes scaled by a percentage. |
| **Plugin** | A Nightscout module that computes or shows something (IOB, AR2, pump status, …). Turned on with `ENABLE`. |
| **Pill** | A small status box in the Nightscout web UI, drawn by a plugin. |
| **AR2** | Nightscout's simple glucose forecast and alarm model. |
| **`created_at`, `date`, `dateString`, `sysTime`, `mills`** | Timestamp fields. Which one applies depends on the collection; see the v1 specs. |
| **`utcOffset`** | The time zone offset, in minutes, that a record was sent with. |
| **`srvCreated`, `srvModified`** | Server-set times (epoch ms) of creation and last change. API v3 history uses `srvModified`. |
| **`identifier`** | The API v3 document ID. Clients may supply it. |
| **Dedup** | Turning a repeated upload of the same record into an update instead of a second copy. Each collection has its own dedup key. |
| **Soft delete** | Marking a record as deleted (`isValid: false`) instead of removing it, so syncing clients learn about the deletion. |

## API and authentication

| Term | Meaning |
|---|---|
| **API v1** | Nightscout's original REST API under `/api/v1`. Most uploaders and followers use it. |
| **API v2** | A few extra routes. Mainly `/api/v2/authorization/request/<token>`, which exchanges an access token for a JWT. |
| **API v3** | The newer REST API under `/api/v3`: identifiers, history and JWT-only authentication. AAPS uses it. |
| **History, incremental sync** | API v3's `GET /{collection}/history/{lastModified}`: everything changed since a given time. |
| **`find[...]`** | API v1's query parameters, e.g. `find[date][$gte]=…`. |
| **`API_SECRET`** | Nightscout's single shared admin password. Clients send its SHA-1 hash in the `api-secret` header. |
| **Access token** | A token for one subject, in the form `<name>-<16 hex>`. |
| **Subject** | A named user or device that tokens are issued for. It has roles. |
| **Role, permission** | A role is a named set of permission strings (e.g. `api:entries:read`). Matching follows Shiro-style wildcards. |
| **Default roles** | What anyone gets without credentials (`AUTH_DEFAULT_ROLES`, `readable` by default in Nightscout). t1scout requires sign-in to read by default ([ADR 0003](adr/0003-auth-and-audit.md)). |
| **JWT** | A signed, short-lived token obtained from an access token. API v3 accepts only a JWT. |
| **Device token** | t1scout's scoped, revocable token, one per device ([ADR 0003](adr/0003-auth-and-audit.md)). |
| **Passkey** | WebAuthn sign-in without a password. The default way people sign in to t1scout. |
| **Audit log** | t1scout's append-only record of writes, sign-ins, token and settings changes, and imports. |
| **Legacy surface** | API v1, v2 and `api-secret` together. t1scout keeps them for compatibility and lets you turn them off ([ADR 0002](adr/0002-api-compatibility-scope.md)). |

## Realtime

| Term | Meaning |
|---|---|
| **socket.io** | The WebSocket library Nightscout uses for live updates. |
| **Namespace** | A socket.io channel. Nightscout has `/` (legacy, the web page), `/storage` (data changes, used by AAPS) and `/alarm` (alarms and announcements). |
| **`dataUpdate`** | The legacy namespace's event carrying new or changed data. |
| **Announcement** | A treatment broadcast to followers as a notification. |

## Clients

| Term | Meaning |
|---|---|
| **xDrip+** | Android CGM app and uploader. |
| **AAPS** | AndroidAPS, an Android closed-loop app. Uses API v3 and socket.io. |
| **Juggluco** | Android CGM app for Libre sensors, with its own Nightscout upload. |
| **Loop, Trio** | iOS closed-loop apps. |
| **Nightguard, xDrip4iOS** | iOS follower and CGM apps. |
| **Nightscout Reporter** | A web app that builds PDF reports from Nightscout data. |

## Project terms

| Term | Meaning |
|---|---|
| **Drop-in replacement** | Existing clients work with t1scout after changing only the server URL. |
| **Pinned reference** | The exact Nightscout release that the specs and compatibility cases are checked against ([api/README.md](api/README.md)). |
| **Case ID** | A stable ID for one specified behaviour, e.g. `v1-entries-052` or `rt-proto-004`. Specs, tests and reviews refer to it. |
| **Compatibility harness** | Tests that run the same cases against the pinned Nightscout and against t1scout, then compare the answers. |
| **ADR** | Architecture decision record, in [adr/](adr/): a short note on what was decided and why. |
| **`staging`, `main`** | `staging` is the integration branch that every PR targets. Releases are merged from `staging` into `main`. |
| **Milestone (M0–M9)** | A phase of the [roadmap](roadmap.md). |
