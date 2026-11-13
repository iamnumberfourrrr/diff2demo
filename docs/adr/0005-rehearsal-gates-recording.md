# No Recording until Rehearsal passes

_Superseded by [ADR 0008](./0008-steps-filmed-one-take-each.md): each Step is filmed into its own Take, and a failing Step is never filmed._

Originally a failed selector was narrated over a frozen screen so the video stayed in sync (README: "A step whose selector fails still gets narrated"), producing Demos that look finished but are not publishable. Now every Plan is rehearsed first, without filming or narration; failed Actions are matched by Fingerprint, then sent to the planner for Repair a bounded number of times, and if any Step still fails the run stops with a per-Step report and no Recording is produced. Rehearsal costs one extra pass through the Target App, which we accept because silent failures are the main thing standing between a generated Demo and a publishable one.
