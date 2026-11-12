# Local Studio served by the CLI; no hosted service

The Studio is a web UI served on localhost by the same CLI that renders Demos, not a hosted service or a desktop app. The Target App, its Auth Profiles, and the source code all live on the developer's machine; a hosted service would have to reach private dev servers and hold user sessions, which is the hardest problem in the product and the one we avoid entirely by staying local. One install covers macOS and Linux with no signing or auto-update pipeline.

## Considered Options

- Desktop app (Tauri/Electron): native feel, but a second release and signing pipeline for the same capability.
- VS Code extension: excludes other editors and cramps video preview.
- Hosted SaaS: reachable from anywhere, but needs network access to private Target Apps and custody of user credentials.
