# Architecture and protocol v1

- **UI:** Tauri 2 local webview, React 19, TypeScript, Vite, Tailwind CSS, Radix dialog, Motion, Zustand, TanStack Virtual. No remote page navigation or telemetry. UI uses structured Rust IPC commands; browser-only display does not simulate actual delivery.
- **Core:** Rust/Tokio. Length-prefixed protobuf frames (max 512 KiB, version 1); receivers validate frame size before allocating and use per-frame timeout. TLS 1.3 only through rustls/ring. Peer certificates are persisted after explicit local confirmation of a reciprocal identity check (v0.3.4 SAS pairing, or the legacy out-of-band full fingerprint procedure). UDP and mDNS are untrusted location hints, never a trust grant. Server/client verify certificates; peer IDs are BLAKE3 certificate fingerprints. Group roster uses the Ed25519 certificate key to sign a domain-separated Protobuf manifest. Every group receive validates owner signature, roster, sender and membership.
- **Data:** SQLite WAL + FULL synchronous. SQLite FTS5 text and attachment filename index plus CJK substring fallback. Durable queue rows per target. Incoming receipts preserve deduplication even after a history item is deleted, avoiding resurrection from retries. Missing or changed source files cannot produce a validated received file; user sees retry/rejection, not success.
- **File flow:** metadata offer -> receiver consent and disk/size checks -> receiver offset -> bounded chunks -> BLAKE3 full-file hash -> rename to private managed destination -> SQLite commit -> ACK. Sender copy default, or explicit path reference. Receiving partials live outside attachment preview scope. An interrupted transfer resumes from actual durable partial size; no all-file memory buffer. ZIP folder archives reject symlinks and nonportable names; archive not extracted automatically. Local attachment save-as creates new file and will not overwrite an existing path. 128 MiB free-space guard on receiving chunks, receiver per-file limit. No arbitrary remote filesystem paths exposed.
- **Group:** immutable v1 roster; all members must pair each other. Owner signs membership list; group invite queued to members. Every group delivery carries same signed manifest, so a non-owner sender can connect and deliver without the owner. No all-device history replication, no message relay.
- **Offline model:** sender and recipient must be simultaneously reachable for delivery. No guarantees if sender is off or OS suspends it. Group member delivery counts reflect recipient ACKs; partial transport writes do not mean peer committed.
- **Trust revocation:** retain conversation history, disable further pairing certificate trust, cancel pending per-peer outbox, invalidate subsequent receive/authenticated chunks. Re-pair by comparing the six-digit SAS on both devices, or by the legacy out-of-band full fingerprint procedure, to reconnect. Already delivered messages cannot be revoked remotely.
- **Privacy:** private key under OS app data, mode 0600 on Unix; not exported in backup. OS protected storage/Windows DPAPI Android Keystore remains a release hardening item. Application DB and files are local **not encrypted at rest** in this preview. Local access is outside transport threat model. A trusted sender may still send hostile content; apps open only via explicit user click. No executable or archive auto-launch/extraction. Real release requires independent security review/malformed traffic tests.
- **Limits:** no DNS/manual public routing, only private IP/CGNAT/link-local/loopback; default listener and discovery IPv4. No public discovery server. mDNS may not cross routed subnets; manually enter local overlay IP. Platform background behavior and Android network policies need native testing. No full release package claim until native builds pass and real-device acceptance.

## 0.3.4 first-contact pairing (development preview)

The default workflow is nearby discovery → select device → compare the same
six-digit short authentication string on **both** displays → each person
explicitly confirms. Either may reject before confirming. Device names and
discovery IDs are hints until verified, and the number is not a password.
A committed positive local decision cannot be "undone" mid-handshake; revoke
trust in Devices if a completed decision must be withdrawn.

The same local TCP port accepts a bounded separate pairing preface, which never
dispatches message or file frames. A provisional certificate-bearing identity
card is length-bounded and validated. A separate fresh TLS 1.3 connection then
proves possession of both exact certificates; the existing trusted transport
is unchanged. The exporter context includes the full ordered client/server
identity cards with protocol domain separation (including names, certificates
and ports). Role-separated HMAC-SHA256 commitments to fresh 256-bit random
nonces precede reveal. The SAS is derived with a distinct HMAC purpose;
neither transmitted as a number nor retained as a long-term credential.
An explicit negative vote is acknowledged over the pairing-only TLS stream, with bounded graceful close, so a concurrent positive vote does not mask a rejection as a transport disconnect. A lost connection without an authenticated negative vote remains a failure, never an acceptance. Both votes must be positive before either node saves a trusted certificate;
a final saved acknowledgement confirms that both saved. If a disconnect
occurs after both votes, one side may have saved while the other did not;
check both device lists and repeat the verified pairing if necessary.
No discovery hint, incoming request, one-sided confirmation, code text,
expired session or transport failure before mutual confirmation grants trust.

Construction uses established TLS exporters and cryptographic primitives
rather than an invented cipher; the application pairing protocol is not a
claimed implementation of ZRTP or a formally audited pairing standard.
Primary references: [RFC 8446](https://www.rfc-editor.org/rfc/rfc8446),
[RFC 9266](https://www.rfc-editor.org/rfc/rfc9266), and
[RFC 6189](https://www.rfc-editor.org/rfc/rfc6189) for the SAS and commitment
approach. A short SAS necessarily has finite guessing resistance; users
must compare all digits and identify the intended physical device. Rate
limits and single active session bounds reduce repeated opportunities and
prompt flooding, but a hostile LAN may still disrupt discovery/availability.
The legacy LP1 exchange/full fingerprint comparison is an explicit advanced
compatibility path for earlier releases, not an automatic fallback. A manually
entered numeric LAN IP can also initiate the same SAS procedure when discovery
is unavailable.
