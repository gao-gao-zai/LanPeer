# LanPeer 0.2 — Quiet Link design direction

Goal: a usable messaging product, not an admin dashboard. A person opening the phone
app should see conversations first and be able to start or return to a conversation
with one familiar action. The Windows app must be designed for space and keyboard
rather than stretch a phone layout. One restrained indigo accent and neutral ink /
surface palette in light and dark mode; typography, spacing, and grouping carry
hierarchy. The visual design and connected-device illustration are original,
implemented with CSS and the project's existing open-source line icons.

## Design research (official sources, reviewed before implementation)
- Android [Common layouts](https://developer.android.com/design/ui/mobile/guides/layout-and-content/common-layouts),
  [Canonical layouts](https://developer.android.com/develop/adaptive-apps/guides/canonical-layouts),
  [Accessibility](https://developer.android.com/design/ui/mobile/guides/foundations/accessibility):
  separate compact list/detail screens, adaptive two-pane layouts, touch-first
  controls, clear back actions and alternatives to gestures.
- Microsoft [List/details](https://learn.microsoft.com/en-us/windows/apps/design/controls/list-details)
  and [Title bar](https://learn.microsoft.com/en-us/windows/apps/design/controls/title-bar):
  keep selected item visible on expanded windows; preserve caption/window drag
  semantics while integrating the title bar with the navigation surface.
- Apple [Motion](https://developer.apple.com/design/human-interface-guidelines/motion),
  [Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars),
  [Searching](https://developer.apple.com/design/human-interface-guidelines/searching):
  motion conveys state change, not decoration; visible contextual actions and
  search scope; respect reduced motion and use brief keyboard feedback.
- Signal [Send a message](https://support.signal.org/hc/en-us/articles/360007060212-Send-a-message)
  and [Chat Folders](https://support.signal.org/hc/en-us/articles/8323539335578-Chat-Folders):
  composer starts with text and a focused attachment action; chat type filtering
  remains close to conversations. Desktop and mobile navigation adapt.
- Telegram [New Theme Editor / animation overview](https://telegram.org/blog/verifiable-apps-and-more)
  and [Chat folders](https://telegram.org/blog/folders):
  snappy transitions and compact scoped navigation; keep text selection available.
  We borrow interaction principles, not colors, trademarks, screenshots or assets.

## Audit of 0.1.1 (existing Chromium desktop + 390x844 phone captures)
- Both had a desktop-like chrome, a marketing eyebrow, tiny text, muted low
  contrast, redundant privacy card, sparse navigation and no clear primary
  first-use action. Chat had a permanent two-row toolbar and fixed input area.
- Outgoing avatars and full metadata on each message added visual noise.
  Attachment buttons inside a form defaulted to submit; switching animated
  conversations could retain outgoing views and duplicate drag/drop listeners.
- Device pages overused bordered cards; raw fingerprint dominated the top.
  Device state wasn't shown in context; discovery must not be called proof of
  online status (nearby broadcast is an untrusted hint).
- Native Android/Windows physical UI was not accessible in this environment.
  User feedback was actual Android installation; screenshots are browser QA.

## Version 0.2 design and behaviors
- Mobile: no redundant desktop title header; 4-destination bottom navigation;
  prominent chat title, search, All/Device/Group filters, a thumb-accessible
  create-chat action, separate full-screen conversation, obvious back and
  identity/profile. Attachments expand from the composer; Enter wraps on touch
  keyboards, the send button sends, and the input grows to a bounded height.
  Android uses adjustResize so keyboard contents are not covered. Browser
  history back and explicit button support returning from detail; actual Android
  system back/IME behavior needs device verification.
- Desktop: compact custom caption bar, clear narrow navigation rail, sidebar
  conversation list, selected state, detail with comfortable readable max width;
  keyboard Ctrl+K (conversation search), Ctrl+N (new), Ctrl+F (in-chat search),
  Enter send, Shift+Enter newline, Esc close search; drag/drop overlay and direct
  attachment actions. 700px breakpoint collapses detail/list rather than squeeze.
- Message history: date separators, clustered bubble shape, group sender
  identification, visible delivery state, copy/delete menu and explicit file
  open/save; jump to latest, only stick to bottom when user is near the latest,
  drafts retained in-memory across page switches (not persistent).
- Devices: visible nearby hint / not discovered, trust status distinct from
  connectivity; name opens a conversation, contextual device management.
  Pairing step order, independently verify full fingerprint (visible in
  expanded local identity section), explicit confirmation unchanged.
- Transfer screens show incoming and outgoing status, not pretend delivery.
  Settings are flat sections instead of nested cards. Dark colors defined as
  distinct tokens rather than inverted. System theme initial default.
- Spring: stiffness 360/damping 34/mass .8, shared tiny nav/filter indicators,
  composer tray, page entering, attachment button rotation, short button press
  feedback. Only one chat is mounted during transitions, preventing duplicate
  IPC subscriptions. CSS 150–260ms where appropriate; reduced-motion disables
  transitions and motion distances (not forced smooth scrolling).
- Android directory selection still unavailable via provider; show disabled
  labeled folder affordance, ordinary files/images are supported. No change to
  trust/protocol, file persistence, backend DB schema or signatures.

## Acceptance and verification
- Build `cd app && npm run build`.
- Run `python scripts/ui-regression.py` with Python Playwright/Chromium. Test-only
  fixture injects Tauri API calls into the browser (never bundled into app).
  Screenshots of real production UI at desktop 1152x780 and mobile 390x844,
  compact 360x640 reduced-motion preview, Windows 380x500 minimum with title bar retained, plus viewport shrink to emulate IME.
  Tests check search/filter, chat selection and back, draft retention, submit
  IPC, attachment tray, history search, pairing, device/transfer/settings
  navigation, dark theme, no overflows/errors, and rapid control transitions.
  This is not native platform integration or physical device performance proof.
- `cargo test --locked -p lanpeer-core` executes the real TLS / storage / group /
  file-stream tests. Native CI produces signed-debug Android ARM64 APK and
  unsigned Windows x64 test installer. Native IME, OS back, real drag/drop,
  rendering performance and two-device LAN remain physical acceptance steps.
- Important: development debug signer may change between Android CI runs.
  Existing app data is not migrated or modified by this redesign. Compare
  certificates before installing over a prior version; don't uninstall an app
  with valuable history just to bypass signature mismatch.


## 0.3 · I 轻盈线描 (user-selected)
- Visual reference: the approved two-phone + Windows mock-up with custom-avatar variant.
  No flattened reference artwork or cloned screenshots are used in the application.
  Original vector path contours use porcelain white, ink outlines, warm orange
  functional strokes and small pale yellow selection surfaces. Desktop top
  navigation contains the existing four destinations; mobile bottom navigation
  also preserves transfers. Compact Windows retains caption controls.
- Static non-scaling SVG contours are laid over actual buttons/bubbles; they never
  participate in layout or intercept input. Selection stroke reveal and subtle
  fill reveal are short, geometry-stable. Navigation uses Motion layout transitions,
  sending uses a small one-shot icon and newly acknowledged bubble motion, and
  progress follows **reported bytes written**, not simulated transfer. There is no
  looping ornament, random jitter, or high-frequency complex shape morph.
  Reduced-motion preference and low-end devices (<=2 CPU threads or 2GB exposed
  device memory) disable nonessential motion; true progress remains truthful.
- Local avatar display preferences are optional; real raster images retain color
  and alpha. The circular editor has zoom/position and pointer drag; it persists
  bounded PNG by stable device/group ID and rejects non-raster input. Default
  original line-art avatars remain available; presence dots are separate elements.
  **This version does not exchange avatars with peers**. User-selected local
  profile and per-peer display override are separate from certificates, the
  chat database and local history backup. Future authenticated avatar exchange
  should use additive optional protobuf fields on TLS delivery/ACK, certificate
  identity as key, explicit publication, monotonic revision/reset, bounded
  format and storage, legacy peer compatibility and replay/clear tests.
  Do not add avatars to UDP/mDNS discovery or fetch remote URLs.
- Existing IPC methods and message wire/database schema are unchanged. Real file
  progress line/ring appears on outgoing message file cards when a matching
  per-peer outbox entry exists; pause/resume invoke the existing backend and
  multiple recipients retain their separate transfer controls. Incoming offers
  continue to be managed in Transfers, since an unaccepted offer is not yet a
  history row. Discovery status is only a nearby broadcast hint, not guaranteed
  authenticated online presence. Browser QA uses synthetic fixture data.
- Android package identifier remains com.gaozai.lanpeer; explicit versionCode
  3000, versionName 0.3.0, native CI checks actual manifest and signer. Prior
  CI debug keys were ephemeral; a new debug certificate cannot cover-install
  over older builds signed differently. Do not uninstall valuable chat data.

## 0.3.1 · Continuous motion revision
The 0.3.0 style is retained; interaction mechanics are replaced rather than
simply shortening springs. The 0.3.1 implementation uses:
- A single persistent navigation stroke and selected-conversation outline,
  animated between measured positions with a 235ms non-overshooting cubic
  curve (.20,.72,.24,1). No unmount/reveal on each change; stable row hitboxes.
- Compact conversation list and detail are live DOM layers with a 245ms
  translate3d transition. The list remains in place under the entering detail;
  exiting detail slides right while the list returns. Exactly one Chat remains
  mounted through its exit, with pointer/keyboard/drag interaction disabled
  immediately, then it is released. Rapid re-entry cancels the release timer.
  Nonselected history is bounded to 12 conversations/100 recent rows in memory,
  avoiding text flicker on revisit; database is still source of truth.
- Tabs preserve the persistent header/navigation, switching content directly
  instead of hiding then fading. Desktop chat content settles by 5px only.
  Composer tray height moves continuously with scroll anchoring, without fade;
  controls compress by 1px/1.5%, success plane and bubble settle once with
  no overshoot. Progress animation is exclusively driven by reported bytes.
- No View Transition screenshot API: an early prototype was measured to cause
  substantially worse cold mobile cadence. A11y reduced motion, devices with
  <=2 exposed CPU threads or 2GB memory, and repeated long interaction frames
  disable nonessential transitions for the session. The runtime scheduler only
  samples rAF for a short user-initiated window, never an idle polling loop.
- `scripts/motion-regression.py` uses actual Chromium production app bundles
  with synthetic IPC, compares the pinned previous bundle (optional
  LANPEER_BASELINE_DIST), measures rAF intervals and rapid changes, checks a
  single persistent selection/underline/panel, no transform overshoot,
  native-action payloads, reduced motion, legacy webview without snapshot
  APIs, hardware-limited and 4x CPU pressure. These headless measurements
  are not real-device FPS; low hardware falls back deliberately.
- 0.3.1 package uses versionCode 3001 and targetSdk 36 for documented
  Android 17 compatibility until full target-37 permission UX is implemented.

### 0.3.2 approved I motion

Desktop conversation outline and independent 66px navigation stroke follow a bounded continuous route; fast retargets coalesce. Settings offers Auto or no animation, persisted locally. Committed message flights are interruptible on navigation, scroll, resize, pointer interaction and motion changes, and never indicate delivery. Transfer traces use actual progress, freeze on pause. Production snapshot polling remains one second.

### 0.3.3 Windows file actions and native titlebar

- File picks, clipboard files/images and drops into the active conversation are staged for review. Confirmation is separate; native plain-text paste keeps the draft caret. Failed sends retain unsent files; at most 32 files and 16 MiB clipboard bytes. Native Windows clipboard supports CF_HDROP Unicode paths, PNG/DIB and Unicode text, not virtual file placeholders.
- Clipboard write durability uses the original writable file handle; Windows FlushFileBuffers requires GENERIC_WRITE (https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers). No elevation or blanket filesystem access is added.
- Windows local file cards expose actual system CF_HDROP/OLE copy-only drag-out, copy file to clipboard and reveal in Explorer; commands resolve message IDs to existing local file paths. Missing local files cannot be exported. Native targets decide whether to accept the copy; the app never removes history/source files.
- Windows title bar routes guarded left-button mouse gestures to native startDragging, excluding navigation/actions. Windows 11 DWM manages genuine top-level corners and native shadow; no competing CSS window border. Windows 10, maximized/snapped windows, VM/remote display may remain square. No custom accessibility-breaking clipping.
- Real Explorer/other-app drop targets, actual WebView2 clipboard and DWM behavior require interactive Windows acceptance; CI exercises Rust-native primitives and core transfer while browser tests exercise renderer IPC, not a physical desktop.

### 0.3.4 — simplified connection and coherent appearance
- Nearby devices are the default entry point; full numeric IP and LP1 identity
  cards stay in the Advanced section. Incoming requests are visible outside
  Devices, without interrupting a message draft. Both screens compare the
  same six-digit value and independently confirm; success follows the core
  pairing result and trusted-device snapshot, not optimistic UI.
- Approved A link mark is used for application/installer icons and brand.
  Original vector is preserved, and Android adaptive foreground is scaled
  to fit the launcher mask safe zone without modifying its line shapes.
- Appearance separates theme, hand-drawn/rounded geometry, bounded ink
  variation, motion and density. Persist preferences locally, preserve
  user avatar colors and identity/data; resetting appearance is not data
  deletion. Settings only expose implemented controls and accurate limits.
