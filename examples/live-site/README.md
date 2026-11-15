# Live website: The Internet

A Project whose Target App is a public website, [The Internet](https://the-internet.herokuapp.com) (pages made for practicing browser automation). There is nothing to start: the config has a `url` and no `start` command, so the Studio uses the site as it is.

```bash
node packages/cli/src/cli.ts studio examples/live-site      # from the diff2demo repository root
```

1. On the **live-site** card, create a **Blank Demo**. The Live Page opens the site's home page, a list of example pages.
2. In the **Start Point**, press *Start* (or first set a start path such as `/login`).
3. Turn on **Teach** and click through, or **Pick** elements. Plan from a commit does not apply: there is no code here, only the live site.

Pages worth trying:

| Path | Exercises |
|---|---|
| `/login` | Sign in with `tomsmith` / `SuperSecretPassword!` (shown on the page), then *Save the sign-in as* in the Start Point |
| `/dropdown` | A native dropdown: Teach records a select Action |
| `/hovers` | Hover Actions that reveal captions |
| `/iframe` | Picking inside a frame (`#mce_0_ifr >>> …`) |
| `/drag_and_drop` | Drag with Teach on: press on box A, let go over box B |
| `/infinite_scroll` | Wheel turns taught as one scroll |
| `/context_menu`, `/add_remove_elements/` | Clicks, and select text then Cmd/Ctrl+C to copy it out of the Live Page |
| `/dynamic_loading/1` | A wait for content that appears after a delay |
| `/key_presses` | Press Actions |

## What differs from a local Target App

- The site can change or go down at any time, and Takes filmed today may not Replay tomorrow. Fingerprints help a Step find a moved element; a removed one fails the Step.
- With no start command, a slow answer or a bot check's error status from the site does not stop the Live Page or filming: the browser opens the site anyway and shows whatever it actually sends.
- The browser carries your locale and timezone and does not announce itself as headless or automated. Sites that go further (CAPTCHAs, browser fingerprinting) still stop it; set `"browser": {"source": "attach"}` to use your own Chrome for those.
- Every Live Page and Take loads the real site over the network, so Steps run slower than on localhost.
- Sign-ins on someone else's site follow their rules: a saved Auth Profile lasts only as long as their session.
