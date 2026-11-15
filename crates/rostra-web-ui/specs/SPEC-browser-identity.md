# SPEC-browser-identity: Browser-held identity signing

## Record justification

Browser custody, HTTP session proofs, public-operation signing, maintenance tasks, and private-message authorization span the browser identity crate, web UI, and client, so no one implementation artifact owns their shared authority boundary.

## Custody and session behavior

Browser-held signing is the default write-login mode. Import and Create Account
derive the existing Rostra identity locally without changing its entropy,
recovery-phrase encoding, event bytes, or signature format. A fresh,
origin-bound challenge proves control before the server creates browser-session
authority. Challenges expire, are single-use, and cannot be transferred between
sessions.

Ordinary full-page navigation and tabs share the authenticated session without
requiring a separate signer tab. The browser persists only authenticated
encrypted identity entropy. The backend persists an independent random wrapping
key and public generation with the session. It stores neither the encrypted
identity nor the identity root. The HttpOnly session cookie remains separate
from the wrapping key. Only the matching proof-authenticated session can retrieve wrapping
material, through a same-origin, non-cacheable response.

Rust/WASM performs wrapping and unwrapping, binding the format version, account,
and session generation. Restoration creates the local signing identity directly,
without exporting the root through JavaScript. Plaintext export is limited to
the local import/create/recovery interface. Corrupt ciphertext, missing storage,
unavailable WASM, or expired authentication must not trigger secret upload or
automatic server trust. Reimport is the recovery path.

Logout and expiry prevent future retrieval of wrapping material. Logout revokes
all exact-session signing connections; browser cleanup removes ciphertext and
live runtimes across tabs on a best-effort basis. This is session-like custody,
not forensic erasure or revocation of a copied identity root. A copied live cookie
and browser ciphertext can recover the root, and retained keys or process
copies cannot be revoked cryptographically.

## Signing and authority

Public mutations use the requesting session's signer, never another session's
root or account-global activation. The browser accepts typed public event and
discovery proposals, checks their account, content commitment, supported kind,
freshness, and approved transport identity where applicable, and refuses
private-message or arbitrary-byte signing. These checks prevent accidental
misuse; they do not independently prove that every field matches an earlier
user gesture.

The backend verifies each exact candidate's returned signature before normal
admission. Browser waits are bounded, hold no database transaction, and do not
replace existing admission, ordering, idempotency, or durable-receipt checks.
Disconnects and canceled replies cannot authorize a different operation.
Missing signers cause writes to fail rather than secretly changing custody.

Multiple tabs can remain connected within a bounded session limit. Head merges,
node announcements, and discovery publication run best-effort while a browser
signer is available. They pause or defer when it disappears; unattended signing
is not promised. Transport and endpoint keys remain independent server
credentials.

Browser signing does not activate private-message authority. Private-message
reads, writes, and device management still require the exact session's
server-held root and active private-message client, even if another session for
the same account has those permissions.

## Explicit server trust and UI

The “Trust this server with my secret passphrase” choice is unchecked by
default. Selecting it enables the supported server-trusted mode, including
private messages. Only that explicit mode names the secret form field for submission. Without JavaScript, users can
use read-only login or explicitly choose the ordinary HTTP server-trusted form;
browser-only signing and local account generation require JavaScript and WASM.

Application navigation and mutation forms remain server-rendered HTTP. The
browser-specific code owns only local custody, proof exchange, signing
transport, and recovery controls. Settings uses the same masked read-only field
and conventional copy action in both custody modes, but browser recovery is
populated locally and never appears in the server response. See
[SPEC-identity-recovery](SPEC-identity-recovery.md) and
[DESIGN-server-rendered-hypermedia](DESIGN-server-rendered-hypermedia.md).

The origin's first-party JavaScript, WASM delivery, browser, extensions, and
host remain trusted. This design prevents normal root upload, not theft by
malicious same-origin code, XSS, a compromised server delivering new code, or a
compromised browser profile.

## Alternatives

A memory-only document cannot retain its identity across ordinary full-page
navigation. A separate keep-open signer tab and a navigation-shell rewrite were
rejected in favor of session wrapping. Storing an unencrypted root in browser
storage would survive navigation but would not preserve the intended split
between backend session material and browser ciphertext.
