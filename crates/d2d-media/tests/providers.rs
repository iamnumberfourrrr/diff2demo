//! OpenAI and ElevenLabs against a fake local server; `say` on macOS.

mod common;

use common::*;
use d2d_media::{ElevenLabsVoice, OpenAiVoice, SayVoice, VoiceProvider, probe_duration};
use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::user::Keys;
use serde_json::Value;

fn cfg(provider: VoiceProviderId) -> VoiceConfig {
    VoiceConfig { provider, voice: None, model: None, speed: None }
}

#[test]
fn openai_posts_speech_request_and_measures_the_clip() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("openai");
    let (url, seen) = fake_server(200, wav_bytes(1.5));
    let keys = Keys { openai: Some("sk-test".into()), ..Keys::default() };
    let mut c = cfg(VoiceProviderId::Openai);
    c.voice = Some("nova".into());
    c.speed = Some(1.25);
    let v = OpenAiVoice::new(&c, &keys, Some(ff)).with_base_url(&url);
    let clip = v.synthesize("Hello there", &dir.join("step-0")).expect("synthesize");
    assert_eq!(clip.file, dir.join("step-0.wav"));
    assert!((clip.duration - 1.5).abs() < 0.05, "duration {}", clip.duration);

    let s = seen.recv().expect("request");
    assert_eq!(s.request_line, "POST /v1/audio/speech HTTP/1.1");
    assert_eq!(s.header("authorization"), Some("Bearer sk-test"));
    assert_eq!(s.header("content-type"), Some("application/json"));
    let body: Value = serde_json::from_slice(&s.body).unwrap();
    assert_eq!(body["model"], "gpt-4o-mini-tts");
    assert_eq!(body["voice"], "nova");
    assert_eq!(body["input"], "Hello there");
    assert_eq!(body["speed"], 1.25);
    assert_eq!(body["response_format"], "wav");
}

#[test]
fn elevenlabs_posts_to_the_voice_url_with_its_header() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("eleven");
    let (url, seen) = fake_server(200, wav_bytes(0.75));
    let keys = Keys { elevenlabs: Some("xi-test".into()), ..Keys::default() };
    let mut c = cfg(VoiceProviderId::Elevenlabs);
    c.voice = Some("my voice".into());
    c.model = Some("eleven_turbo_v2".into());
    let v = ElevenLabsVoice::new(&c, &keys, Some(ff)).with_base_url(&url);
    let clip = v.synthesize("Hi", &dir.join("a")).expect("synthesize");
    assert_eq!(clip.file, dir.join("a.mp3"));
    assert!((clip.duration - 0.75).abs() < 0.05, "duration {}", clip.duration);

    let s = seen.recv().expect("request");
    assert_eq!(s.request_line, "POST /v1/text-to-speech/my%20voice?output_format=mp3_44100_128 HTTP/1.1");
    assert_eq!(s.header("xi-api-key"), Some("xi-test"));
    let body: Value = serde_json::from_slice(&s.body).unwrap();
    assert_eq!(body["text"], "Hi");
    assert_eq!(body["model_id"], "eleven_turbo_v2");
    assert_eq!(body["voice_settings"]["speed"], 1.0);
}

#[test]
fn a_missing_key_is_reported_before_any_request() {
    let dir = temp_dir("nokey");
    let o = OpenAiVoice::new(&cfg(VoiceProviderId::Openai), &Keys::default(), None);
    assert_eq!(
        o.synthesize("x", &dir.join("a")).unwrap_err().0,
        "Missing API key: set OPENAI_API_KEY in the environment or the nearest .env"
    );
    let e = ElevenLabsVoice::new(&cfg(VoiceProviderId::Elevenlabs), &Keys::default(), None);
    assert!(e.synthesize("x", &dir.join("a")).unwrap_err().0.contains("ELEVENLABS_API_KEY"));
}

#[test]
fn an_http_error_names_the_host_and_carries_the_body() {
    let dir = temp_dir("httperr");
    let (url, _seen) = fake_server(401, br#"{"error":"bad key"}"#.to_vec());
    let keys = Keys { openai: Some("nope".into()), ..Keys::default() };
    let v = OpenAiVoice::new(&cfg(VoiceProviderId::Openai), &keys, None).with_base_url(&url);
    let e = v.synthesize("x", &dir.join("a")).unwrap_err().0;
    assert_eq!(e, format!("{} responded 401: {{\"error\":\"bad key\"}}", url.trim_start_matches("http://")));
    assert!(!dir.join("a.wav").exists(), "nothing is written for a failed request");
}

#[test]
fn say_speaks_to_an_aiff_on_macos() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("say");
    let v = SayVoice::new(&cfg(VoiceProviderId::Say), Some(ff.clone()));
    if !cfg!(target_os = "macos") {
        assert!(v.synthesize("x", &dir.join("a")).unwrap_err().0.contains("only works on macOS"));
        return;
    }
    let clip = v.synthesize("-hello from the test", &dir.join("a")).expect("say");
    assert_eq!(clip.file, dir.join("a.aiff"));
    assert!(clip.duration > 0.5 && clip.duration < 10.0, "duration {}", clip.duration);
    assert_eq!(probe_duration(Some(&ff), &clip.file).unwrap(), clip.duration);
}

#[cfg(not(feature = "kokoro"))]
#[test]
fn kokoro_without_the_feature_says_what_to_do() {
    let v = d2d_media::KokoroVoice::new(&cfg(VoiceProviderId::Kokoro), None);
    let e = v.synthesize("x", &temp_dir("kokoro").join("a")).unwrap_err().0;
    assert!(e.contains("does not include the local \"kokoro\" voice"), "{e}");
}
