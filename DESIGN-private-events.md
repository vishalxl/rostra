# Plan: Own-Endpoint Private Events (Phase 1)

This is an implementation plan for **private events** whose **headers propagate
to everyone** (so the signed event DAG stays complete) and whose **bodies are
served only to the author's own remote endpoints**. Public events keep their
current behavior. Access-list events (Phase 2, see
[`DESIGN-restricted-events.md`](DESIGN-restricted-events.md)) are reserved for
later and are **not** implemented here.

This is a plan, not a specification. Before changing governed code, read the
linked specs and `SECURITY.md` files named in §9 and update them alongside the
code (Linked Specs convention, `CONVENTIONS.md`, `AGENTS.md`).

---

## 1. Goal, scope, and DAG reasoning

A private event is a signed `Event` whose header marks it with access class
`PrivateOwnOnly` (`0b01`). Policy:

| Data | Own remote endpoint (authenticated) | Any other p2p peer |
|---|---|---|
| `Event` header (`SignedEvent`, parents, `content_hash`, flags, signature) | **Sent as usual** | **Sent as usual** |
| `EventContentRaw` body (Bao stream) | **Allowed**, only for events authored by `self.our_id` | Denied |

**Why headers are public:** a child `Event` stores `parent_prev` and
`parent_aux` as `ShortEventId`s — 16-byte prefixes of the *parent header's*
BLAKE3 hash (`Event::compute_id`, `crates/rostra-core/src/event/bincode.rs:69`),
and `Event::sign_by` signs the bincode-encoded header
(`crates/rostra-core/src/event/ed25519.rs:8`). A child's signature therefore
binds to its parents' **header IDs**, while each event's own body is committed
separately by `content_hash` in its header. Propagating all headers keeps the
DAG traversable and verifiable, gives peers the `ShortEventId`/`content_hash`
they need to request bodies, and matches Rostra's existing model where headers
sync independently of content (`content: None` for deleted/pruned/missing
payloads). Withholding bodies does not break DAG verification.

In scope:
- 2-bit access class in `Event::flags` (bits 2–3): `0b00` public,
  `0b01` private, `0b10` reserved for access lists, `0b11` reserved/fail-closed.
- Signed proof of `RostraId` ownership over the p2p connection.
- Body-only authorization gate on every content-serving and content-fetch path.
- Ingress admission: only `self.our_id` may author private events.

Out of scope (Phase 2):
- `EventKind::ACCESS_LIST`, `key_aux` list references, the access-list DB index,
  and optional E2EE body encryption with key wraps.
- Bumping `ROSTRA_P2P_V0_ALPN` (decision in §6; only needed if hard exclusion
  of legacy peers is required).

---

## 2. Access class encoding (`rostra-core`)

`Event::flags` is a `u8` (`crates/rostra-core/src/event.rs:133`). Bits 0–1 are
`DELETE_PARENT_AUX_CONTENT_FLAG` (1) and `SINGLETON_FLAG` (2). Bits 2–3 become
a 2-bit access class, read as `(flags >> 2) & 0b11` with the high bit first:

| Bits 3..2 | Value | Meaning | Behavior |
|---|---|---|---|
| `00` | `0b00` | `Public` | Current events; zero wire/DB change |
| `01` | `0b01` | `PrivateOwnOnly` | Headers public; body only to authenticated own endpoints |
| `10` | `0b10` | `ReservedAccessList` | Phase 2 placeholder; fail closed on body serving today |
| `11` | `0b11` | `Reserved` | Unknown class; fail closed on body serving |

Implementation:
1. Add `AccessClass` enum (`Public`, `PrivateOwnOnly`, `ReservedAccessList`,
   `Reserved`) in a standalone module under `crates/rostra-core/src/event/`.
2. Add `Event::access_class() -> AccessClass` and
   `Event::PRIVATE_OWN_ONLY_CLASS_BITS: u8 = 0b01`, `ACCESS_CLASS_MASK: u8 = 0b1100`,
   `ACCESS_CLASS_SHIFT: u32 = 2`.
3. Update the `Event::flags` doc comment (`event.rs:115-133`) to document the
   2-bit field and that unknown classes must fail closed on body delivery.
4. Encode new private events with `flags` bits 2–3 set to `0b01`; signature
   covers `flags`, so a relay cannot downgrade a private event to public.

`AccessClass` is the **only** way body-authorization code inspects the class.
Do not scatter raw `flags & bit` checks; adding `ReservedAccessList` in Phase 2
then extends one authorization predicate plus the new DB index.

---

## 3. Security model and assumptions

- **Own identity is the authorization root.** A remote endpoint is "mine" iff
  it proves possession of the secret key for `self.our_id` (ed25519,
  `RostraIdSecretKey` in `crates/rostra-core/src/id.rs:204`). Multi-device
  nodes sharing the same identity therefore share that signing key; distinct
  device keys under one identity are **not** authorized in Phase 1.
- **iroh transport identity is not Rostra identity.** `conn.remote_id()`
  (`iroh::PublicKey`/`EndpointId`) is a rotating transport key. It is used only
  as *channel binding* for the signature and as the key for cached connection
  authority, never as proof of `RostraId`.
- **Fail closed on bodies.** Any body request for an event whose class is not
  `Public`, and whose connection is not
  `PeerAuthority::OwnIdentity(self.our_id)`, is denied before DB reads or Bao
  writes. Missing/unparseable auth data denies; it never falls back to public
  behavior.
- **Egress containment, not receiver enforcement.** Legacy peers ignore unknown
  flag bits, so they will serve any private body they hold. They will receive
  private *headers* (desired, and harmless), but Phase 1 guarantees they never
  receive private *bodies*, so they cannot serve them.
- **Metadata visibility.** Headers expose existence, author, timestamp, kind,
  parent IDs, `content_len`, and `content_hash` (BLAKE3 of the body). Only the
  body is private. `content_hash` is over plaintext in Phase 1, so bodies must
  have enough entropy that the hash is not guessable; Phase 2 may add E2EE.
- **Best-effort deletion still applies** (`SPEC-event-graph.md`): a private body
  already replicated to an own endpoint cannot be cryptographically erased.

---

## 4. Wire protocol (`rostra-p2p`)

Existing framing in `crates/rostra-p2p/src/connection.rs` is unchanged:

```
[2 B RpcId BE][4 B body length BE][bincode body]   // request, MAX_REQUEST_SIZE = 4 KiB
[1 B return code]                                   // 0 = success
[4 B length BE][bincode response]                   // response
[Bao stream]                                        // content only, 16 KiB blocks
```

`STD_BINCODE_CONFIG` is big-endian varint (`crates/rostra-core/src/bincode.rs:13`).
`ShortEventId` is 16 B, `RostraId` is 32 B, `EventSignature` is 64 B.

### 4.1 New RPC IDs

Add to `RpcId` (`connection.rs:152`) and `Display` (`connection.rs:136`):

| ID | Name | Request | Response |
|---|---|---|---|
| `8` | `GET_AUTH_CHALLENGE` | `GetAuthChallengeRequest;` | `GetAuthChallengeResponse([u8; 32])` |
| `9` | `AUTH_OWN_IDENTITY` | `AuthOwnIdentityRequest { signer: RostraId, challenge: [u8; 32], sig: EventSignature }` | `AuthOwnIdentityResponse;` |
| `10` | `GET_PRIVATE_CONTENT` | `GetPrivateContentRequest(ShortEventId)` | `GetPrivateContentResponse(bool)` + Bao body if `true` |

Unknown RPC IDs are already dropped by old peers
(`request_handler.rs:340`), so IDs 8–10 are backward-compatible on the wire.

### 4.2 Authentication handshake

1. Client calls `GET_AUTH_CHALLENGE` on a bidirectional stream. Server generates
   32 random bytes, stores `(challenge, expiry)` bound to
   `(conn.remote_id(), server endpoint.id())`, and returns it. Bound challenges
   prevent cross-connection and cross-server replay; expiry uses the existing
   inbound timeout budget (`INBOUND_IDLE_TIMEOUT`, `INBOUND_HANDSHAKE_TIMEOUT`).
2. Client signs with its `RostraId` secret key:

   ```
   b"rostra-p2p-v0/own-identity/v1"
     || server_iroh_id_bytes
     || requester_iroh_id_bytes
     || challenge
   ```

   using `SigningKey::from(secret_key).sign(...)` (same ed25519 primitives as
   `crates/rostra-core/src/event/ed25519.rs`), and sends `AUTH_OWN_IDENTITY`.
3. Server verifies with `Event::verify_signature_raw(signed_bytes, sig, signer)`
   (`ed25519.rs:33`), requires `signer == self.our_id`, checks challenge expiry
   and that `conn.remote_id()` matches the bound transport key, consumes the
   challenge (one use), and sets `PeerAuthority::OwnIdentity(self.our_id)` on
   the connection state keyed by `conn.remote_id()`.
4. Any failure returns a non-zero 1-byte return code (e.g.
   `RETURN_CODE_AUTH_DENIED`) and does not set authority.
5. Authority is per connection: reconnecting or changing transport key requires
   re-authentication. Do not persist authority across connections.

`AUTH_OWN_IDENTITY` request size: 32 + 32 + 64 = 128 B + framing, well under
`MAX_REQUEST_SIZE = 4096`.

### 4.3 Body-only private content fetch

`GET_PRIVATE_CONTENT(ShortEventId)` is served **only** when:
- connection has `PeerAuthority::OwnIdentity(self.our_id)`,
- the event exists locally, `event.author() == self.our_id`, and
- `event.access_class() == AccessClass::PrivateOwnOnly`.

Response is `1 B success` + `GetPrivateContentResponse(bool)` + Bao content
rooted at `event.content_hash()` using `Connection::write_bao_content`
(`connection.rs:554`). No `SignedEvent` is written. Unauthorized requests return
a uniform `RETURN_CODE_DENIED` (no existence oracle).

---

## 5. Enforcement points

Because headers are public, all header RPCs (`GET_EVENT`, `GET_ANCESTORS`,
`GET_HEAD`, `WAIT_HEAD_UPDATE`, `WAIT_FOLLOWERS_NEW_HEADS`, Pkarr) keep their
current behavior. Only **body** paths change.

### 5.1 Inbound server handlers (`crates/rostra-client/src/task/request_handler.rs`)

Pass `PeerAuthority` (derived from `conn.remote_id()`) into body-handling
handlers.

| Handler | Line | Change |
|---|---|---|
| `handle_get_event_content` | 601 | If `event.access_class() != Public` and connection is not `OwnIdentity(our_id)`, deny with a uniform non-zero return code before reading/sending Bao |
| `handle_feed_event` | 381 | Keep header admission (`try_process_event`) as usual; if `event.access_class() != Public` and connection is not `OwnIdentity(our_id)`, write `RETURN_CODE_DOES_NOT_NEED` and return **without** reading or ingesting the Bao body |
| new `handle_get_auth_challenge`, `handle_auth_own_identity`, `handle_get_private_content` | — | Implement §4.2–4.3, wired into dispatch at `request_handler.rs:315` |

Use the existing admission limits (`InboundAdmission`,
`MAX_CONCURRENT_RPCS_PER_CONNECTION`, timeouts) for the new RPCs; no new
unbounded work. Note `handle_get_event_content` currently calls
`db.get_event_content(event_id)` before checking the event's class; the class
check must happen first.

### 5.2 Outbound replication and connection cache (`crates/rostra-client`)

Audit every outbound body fetch/push so private bodies are never requested from
or pushed to non-own peers:
- `crates/rostra-client/src/util/rpc.rs`:
  `download_events_from_child`, `get_event_content_from_followers`,
  `fetch_payload_batch` — header traversal stays unchanged; when a `VerifiedEvent`
  has `access_class() != Public`, only query `OwnIdentity` peers (or local
  storage) for its content, and never push it via `feed_event` to others.
- `crates/rostra-client/src/connection_cache.rs` (including `holders`) — do not
  advertise or inherit retention of private *bodies* for non-own peers; never
  select non-own peers as sources for private content.
- `crates/rostra-client/src/task/`: head-update broadcaster and sync tasks keep
  propagating headers unchanged; no private body transfers to non-own peers.

Own endpoints acquire private bodies via a dedicated client method on
`Connection`: `get_private_content_with_guard(event_id, guard)` calling
`GET_AUTH_CHALLENGE` → `AUTH_OWN_IDENTITY` (cached per connection) →
`GET_PRIVATE_CONTENT`, retaining the caller-owned acquisition guard through
ingestion (same discipline as `get_event_content_with_guard`, `connection.rs:642`).

### 5.3 Database (`crates/rostra-client-db`)

- Ingest (`try_process_event`): admit `PrivateOwnOnly` only when
  `event.author == self.our_id`; reject `ReservedAccessList` and `Reserved`
  classes fail-closed for body admission. Keep verification → admission →
  mutation ordering atomic (`crates/rostra-client-db/SECURITY.md`).
- Add a DB-level guard for content reads used by p2p (e.g.
  `get_event_content_authorized(event_id, peer_authority)`), so a future
  content-by-hash path cannot bypass the class check. Content remains
  deduplicated by `ContentHash`; if a private payload's bytes also appear in a
  public event, deny serving when *any* referencing event is non-`Public`.
- Retention/pruning (`Disabled`/`DryRun`/`Enforce`, stable `RostraId` ranking):
  ensure private content is excluded from shared quota pressure or separately
  accounted, so an own endpoint's private bodies are not evicted under global
  pressure. Projections may still be dematerialized and rebuilt from retained
  signed events.

### 5.4 Authoring and Web UI / API

- Local authoring of `PrivateOwnOnly` events uses the same signing and one-use
  head consumption (`social_post_if_head`, `crates/rostra-client/SECURITY.md`);
  private events remain in the local DAG and local projections.
- `/api/` and `-managed` writes (if extended) may author private events only
  for the authenticated local identity; `POST /api/{id}/publish` can author a
  private event by setting `flags` bits 2–3 to `0b01` and signing it.
- `GET /api/{rostra_id}/private-event-content/{event_id}` serves only the raw
  private body via `application/octet-stream` with `no-store` and `nosniff`,
  requiring `X-Rostra-Api-Version: 0` and `X-Rostra-Id-Secret` proving control
  of `{rostra_id}` (403 on mismatch, 404 for non-private/absent/foreign
  events). No signed header is returned on this route.
- Never expose retained private bodies on general HTTP routes (follow the DM
  route discipline in `SECURITY.md`).
- Pkarr representative and head advertisements stay unchanged: private headers
  are public, so the DAG remains complete for followers.

---

## 6. Compatibility and upgrade decision

- `Event::flags` doc already requires clients that do not understand a bit to
  accept and ignore it, so private headers propagate cleanly to legacy peers
  and the header DAG stays consistent across the network.
- Legacy peers ignore bit 2 and will serve private bodies if they hold them.
  Phase 1 prevents that by never sending private bodies to them (§3, §5).
- **Decision point:** if you need protocol-level exclusion of legacy peers as
  body holders, bump `ROSTRA_P2P_V0_ALPN` in
  `crates/rostra-p2p-api/src/lib.rs` and refuse the old one. That trades
  interoperability for a hard guarantee. Default plan: keep `rostra-p2p-v0`
  and rely on egress containment.

---

## 7. Implementation order

1. **Core class** — `AccessClass`, `Event::access_class()`, flags docs, unit
   tests for all four class values and unknown-bit tolerance.
2. **Wire types** — `RpcId` 8–10, request/response structs, `Connection`
   client methods, `rpc_request_to_bytes_test`-style encoding tests.
3. **Auth handshake** — challenge store (bounded, expiring, single-use),
   ed25519 verification, `PeerAuthority` on connection, adversarial tests.
4. **Server handlers** — `GET_AUTH_CHALLENGE`, `AUTH_OWN_IDENTITY`,
   `GET_PRIVATE_CONTENT`, plus body gates in `handle_get_event_content` and
   `handle_feed_event` (§5.1).
5. **Client egress** — peer selection/filters for private bodies in §5.2; add
   the guarded private-content acquisition method.
6. **DB admission & queries** — class-aware ingest and authorized content read
   (§5.3).
7. **Authoring & local visibility** — private event creation, local
   projections (§5.4).
8. **Specs, docs, full test run** — §9, then `cargo nextest run` and
   `just final-check`.

---

## 8. Test plan

- **Unit**: `access_class()` for `0b00`/`0b01`/`0b10`/`0b11` combined with
  bits 0–1; encoding sizes of new RPC requests; signature verification helper.
- **Adversarial**:
  - forged `signer` or wrong iroh transport key,
  - replayed challenge / expired challenge / cross-server challenge,
  - signature from a different `RostraId` than `self.our_id`,
  - foreign-authored event with `PrivateOwnOnly` flag,
  - `ReservedAccessList` and `Reserved` classes fail closed on body serving,
  - unauthorized `GET_EVENT_CONTENT` and `GET_PRIVATE_CONTENT` for a guessed
    private `ShortEventId`,
  - `FEED_EVENT` carrying a private body from an external peer (header accepted,
    body rejected),
  - shared content bytes / `ContentHash` collision with a public event.
- **Integration / property** (extend `crates/rostra-client-db/docs/property-testing.md`
  and `crates/rostra-client/tests/`): two own endpoints + one external peer;
  arbitrary delivery permutations, duplicates, split envelope/content delivery,
  replay, and reconnect. Assert exact bytes on the wire: external peer receives
  **all private headers** (DAG converges) and **zero private bodies**; own
  endpoints receive private bodies (Bao only) after auth; public behavior is
  unchanged.

---

## 9. Governance and docs to update

Per `AGENTS.md`, `CONVENTIONS.md`, and crate `AGENTS.md` files, read before
changing governed code and update linked specs in the same change:

- `crates/rostra-core/specs/SPEC-event-graph.md` — 2-bit access class,
  author admission rule for private events, headers-public/bodies-gated rule.
- `specs/ARCH-rostra.md`, `crates/rostra-client/specs/ARCH-client-runtime.md` —
  auth handshake, private-body source selection and replication filtering.
- `crates/rostra-client-db/specs/ARCH-client-database.md`,
  `crates/rostra-client-db/specs/SPEC-event-content-lifecycle.md` —
  class-aware ingest and content reads, retention interaction.
- `SECURITY.md`, `crates/rostra-client/SECURITY.md`,
  `crates/rostra-client-db/SECURITY.md` — state the private-body boundary and
  fail-closed rule.
- Code conventions: standalone modules (no inline `mod`), structured `tracing`
  logging, no line-by-line comments.

---

## 10. Phase 2 handoff (not implemented now)

Bit value `0b10` (`ReservedAccessList`) is reserved for access-list events:
- Add `EventKind::ACCESS_LIST` and the `AccessList` CBOR payload with
  `key_aux`/`parent_aux` list reference per `DESIGN-restricted-events.md`.
- Add the `(author, short_event_id_or_key_aux) -> BTreeSet<RostraId>` DB index.
- Generalize the body authorization predicate from `signer == self.our_id` to
  `signer == event.author || access_list.members.contains(&signer)`.
- Decide whether to add E2EE body encryption for untrusted relays.
- Keep `0b11` reserved and fail-closed.
