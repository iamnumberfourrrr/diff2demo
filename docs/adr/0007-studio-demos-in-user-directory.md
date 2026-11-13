# Studio Demos live in the user directory, not the repository

The Studio keeps every Demo it creates under `<userDir>/studio/projects/<project>/demos/<demo>/`: Plan, the last recording run, Takes with their Guide shots, Narration clips and the outputs. Nothing is written into the repository except the committed config (ADR 0006). This keeps media and work-in-progress out of git history and lets the Studio manage many Demos per Change freely. The cost is that Studio Plans are not shared with teammates through the repository; a Plan meant for the team is exported with the CLI flow (`--plan` files live wherever the author puts them).

## Considered Options

- `demos/<name>/` in the repository with the Plan committed and media gitignored: shared Plans, but the Studio writes into the working tree and every Take dirties it.
- Everything in the repository: simplest, but videos bloat history.
