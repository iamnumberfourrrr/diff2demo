# Mobile apps are a second Platform of the one engine, driven over each OS's own tools

The owner wants Demos of Android and iOS apps, and of web apps on a phone, not only desktop web pages (decided 2026-11-28; the charter's "mobile" exclusion is lifted). A Plan names its **Platform** (`web`, `android`, `ios`; missing means `web`). The recording loop, Takes, Repair, Fingerprints, Narration and outputs stay one engine ([ADR 0001](./0001-one-recording-engine.md)); only what drives the screen changes behind a `Driver` trait. Android is driven with `adb` (UIAutomator hierarchy dumps, `input`, `screenrecord`); iOS with `xcrun simctl` and WebDriverAgent over HTTP. Mobile web is the `web` Platform with a phone device preset: mobile viewport, touch, a phone user agent.

## Decisions

- **No Appium, no Maestro.** Both add a Node or JVM runtime and their own command model; the binary stays small and the Action vocabulary stays ours ([ADR 0012](./0012-rewrite-in-rust-for-the-smallest-binary.md)). We talk to WebDriverAgent directly, as we talk to Chrome over CDP instead of through Playwright.
- **One Action vocabulary, checked per Platform at plan time.** `click` is a tap, `scroll` a swipe, `goto` opens a deep link, `press` adds `Back` and `Home`. `hover`, `select` and click modifiers have no meaning on a touch screen: `Plan::validate` refuses them on `android` and `ios`, so a Plan never fails silently mid-film.
- **Selectors are shared.** `role=button[name="Save"]` and `text=…` resolve against the accessibility hierarchy; `id=` matches a resource-id or accessibilityIdentifier (kept as the Fingerprint's `testId`), `desc=` a content-desc or label. The `Fingerprint` struct is unchanged.
- **Overlay is drawn after capture.** Apps cannot take the in-page JS overlay, so the Driver logs each tap and ring with its time and ffmpeg draws them over the Take.
- **Device tools are prerequisites, not bundled.** `setup` fetches Android platform-tools; iOS needs Xcode, which only the author can install. `doctor` checks both.

## Consequences

- Filming apps runs on the author's machine: an Android emulator needs hardware virtualization (macOS, or Linux with KVM), iOS needs macOS. Parsing, selectors, validation and overlay are tested anywhere with recorded fixtures; device tests sit behind `D2D_DEVICE_TESTS=1`.
- Android ships before iOS. The Studio's Live Page and Pick come after CLI Demos of apps are reliable.
- Native desktop and terminal surfaces stay out of scope.
