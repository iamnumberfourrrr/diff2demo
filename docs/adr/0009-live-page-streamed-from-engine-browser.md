# The Live Page is the engine's own browser, streamed into the Studio

The author defines Steps against a Live Page: the Target App running inside the Studio, driven by hand, where elements are Picked and Actions are Taught. The Live Page is not an `<iframe>`. It is a page opened by the same `openSession` filming uses (launch with the Demo's Auth Profile, attach to the author's Chrome, or remote), streamed into the Studio with CDP `Page.startScreencast`, with mouse, keyboard and scroll sent back through CDP `Input.dispatch*`. Signed-in Target Apps usually forbid framing (`X-Frame-Options`, `frame-ancestors`) and withhold SameSite cookies from a page framed by `127.0.0.1:4545`, so an iframe would fail exactly where credential reuse matters. Streaming also guarantees that what the author Picks on is the browser, identity, viewport and color scheme that filming sees.

The Live Page is not where filming happens. Each open Demo has its own Live Page; it freezes while a filming job runs on that Demo and resumes afterwards. Filming still opens its own browser and Replays from the Start Point, so a Take never depends on what the author did by hand. Because free browsing can leave the Live Page somewhere the Plan never goes, the Studio tracks where the Plan leaves the page and, when the author Picks off the Plan, offers to add a "Go to" first or to Replay to that point.

## Considered Options

- `<iframe>` of the Target App: cheapest, but breaks on framing headers and SameSite cookies, i.e. on most signed-in apps.
- A separate visible browser window beside the Studio with an injected picking overlay: real-browser fidelity, but the Step pane and the page live in two windows, and attach mode would mean driving the author's own window.
- Filming inside the Live Page: no second browser and no second attach prompt, but Takes would inherit hand-made state and stop being reproducible (ADR 0008).

## Consequences

- Input forwarding is the Studio's job: pointer, wheel, keyboard (including IME and clipboard paste) and a Live Page address bar must be translated to CDP; anything not forwarded cannot be done on the Live Page.
- In attach mode the Live Page and each filming run are separate CDP connections, so Chrome asks the author to Allow each.
