# Steps are filmed one Take each; no separate Rehearsal

ADR 0005 ran the whole Plan once unfilmed (Rehearsal) and only then filmed it in one pass. In practice the author works Step by Step: fix one Step, look at it, move on. A whole-Plan pass, then a whole-Plan Recording, then splicing a re-recorded Step back in, was slow and made the author wait for Steps they had not touched. Now every Step is filmed into its own Take. To film Step N, the Setup and Steps before it are replayed unfilmed, then Step N is filmed paced to its Narration. A Take is kept only when every Action in it succeeded. A failing Step's frames are thrown away, then its target is matched by Fingerprint or the Step is Repaired, and it is filmed again. Render no longer drives a browser: it joins the fresh Take of every Step with the Narration. ADR 0005's guarantee still holds per Step: no failed Action is ever in a Demo.

A Take is identified by a digest of its Step (Narration and Actions, without Fingerprints). It goes stale when that Step changes, or when its Narration clip grows longer than the Take. When the Setup or an earlier Step's Actions change, the Take is only marked as possibly not following on smoothly; Render is still allowed, and the author decides whether to film it again. Because each Take is its own video, a wait can be cut from it (`cut`): filming pauses while the Target App keeps working.

## Considered Options

- Keep Rehearsal as a gate before filming: every change costs a full unfilmed pass plus a full filmed pass.
- One continuous Recording with per-Step splicing (the M2 re-record): it re-encoded the whole video, and only worked when no other Step had changed.
- Treat any change before a Step as making its Take stale: correct but punishing. A selector fix in Step 2 would force re-filming every later Step, even though it rarely changes what they show.
