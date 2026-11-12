# Repo config and Stages are committed; secrets and Auth Profiles are not

Each repository carries a committed diff2demo config (start command, base URL, UI paths, Stages, voice, model) created by `init` and editable in the Studio, and its Stages live in the repository next to it. This replaces command-line flags and the hard-coded UI file-type list in `plan.js`, so any teammate gets the same Demo setup and repositories in non-JS stacks declare their own UI paths. Provider keys and Auth Profiles live only in the user's directory and are never written into the repository.

## Considered Options

- Flags only (status quo): nothing to share, every run re-specifies the setup.
- Per-repo config in the user directory: private, but not shared with teammates and lost on a new machine.
