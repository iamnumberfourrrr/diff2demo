//! Where ffmpeg is found. One test, because it edits the process environment.

use std::os::unix::fs::PermissionsExt;

use d2d_media::FfmpegPath;

#[test]
fn ffmpeg_is_resolved_from_env_then_user_dir_then_path() {
    let home = std::env::temp_dir().join(format!("d2d-media-resolve-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let fake = |p: &std::path::Path| {
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // SAFETY: this is the only test in this binary, so nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("DIFF2DEMO_HOME", &home);
        std::env::set_var("PATH", home.join("nowhere"));
        std::env::remove_var("DIFF2DEMO_FFMPEG");
    }
    let e = FfmpegPath::resolve().unwrap_err().0;
    assert!(e.contains("diff2demo setup") && e.contains("DIFF2DEMO_FFMPEG"), "{e}");

    let on_path = home.join("onpath");
    std::fs::create_dir_all(&on_path).unwrap();
    fake(&on_path.join("ffmpeg"));
    unsafe { std::env::set_var("PATH", &on_path) };
    assert_eq!(FfmpegPath::resolve().unwrap().path(), on_path.join("ffmpeg"));

    fake(&home.join("bin").join("ffmpeg"));
    assert_eq!(FfmpegPath::resolve().unwrap().path(), home.join("bin").join("ffmpeg"), "the fetched copy beats PATH");

    let pinned = home.join("pinned");
    fake(&pinned);
    unsafe { std::env::set_var("DIFF2DEMO_FFMPEG", &pinned) };
    assert_eq!(FfmpegPath::resolve().unwrap().path(), pinned, "the env var beats everything");

    unsafe { std::env::set_var("DIFF2DEMO_FFMPEG", home.join("missing")) };
    assert!(FfmpegPath::resolve().unwrap_err().0.contains("DIFF2DEMO_FFMPEG is set to"));
    let _ = std::fs::remove_dir_all(&home);
}
