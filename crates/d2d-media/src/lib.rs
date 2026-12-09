//! Media for diff2demo: everything between "a Plan, Takes and a voice" and "the files an author ships".
//!
//! ffmpeg is an external prerequisite, found at run time ([`FfmpegPath::resolve`]: `$DIFF2DEMO_FFMPEG`, then
//! `<user dir>/bin/ffmpeg`, then `ffmpeg` on PATH). All blocking, no async runtime.
//!
//! # Public API
//!
//! - [`ffmpeg`]: [`FfmpegPath`] (`new`, `resolve`, `path`, `run(args, what)`, `banner`, `probe_duration`,
//!   `probe_video -> VideoInfo{width,height,duration}`, `encoders -> Encoders{libx264,aac}`) and the same as free
//!   functions taking `&FfmpegPath`.
//! - [`voice`]: the [`VoiceProvider`] trait (`id`, `synthesize(text, base) -> Clip{file, duration}`),
//!   [`create_voice`] / [`create_voice_with`], [`default_voice`], [`provider_name`], and the providers
//!   [`SayVoice`], [`OpenAiVoice`], [`ElevenLabsVoice`], [`KokoroVoice`] (the last needs the `kokoro` feature
//!   for synthesis and says so when absent).
//! - [`narration`]: [`narrate`] (every Step of a Plan, deduplicated, cached) and [`narrate_clip`] (one line).
//! - [`outputs`]: [`write_outputs`] (mp4, `.srt`, `.preview.gif`, `.guide.md` + `.guide/`) and its parts
//!   [`write_demo`], [`write_srt`], [`write_preview`], [`write_guide`]; the joined-video types [`Recording`] and
//!   [`TimelineEntry`].
//! - [`report`]: [`render_report`] and the data it renders ([`RecordReport`], [`Failure`], [`RepairRecord`]).
//! - [`listen`]: Talk-through. [`listen::Listening`] records the microphone through ffmpeg; [`listen::transcribe`]
//!   turns the sound into timed [`d2d_types::taught::Spoken`] segments (OpenAI-compatible endpoint).
//! - [`digest`]: stable SHA-256 hex of a string, for content-addressed caches.

pub mod digest;
pub mod ffmpeg;
pub mod listen;
pub mod narration;
pub mod outputs;
pub mod report;
pub mod voice;

pub use digest::digest;
pub use ffmpeg::{Encoders, FfmpegPath, VideoInfo, ffmpeg, ffmpeg_encoders, probe_video};
pub use narration::{narrate, narrate_clip};
pub use outputs::{Recording, TimelineEntry, write_demo, write_guide, write_outputs, write_preview, write_srt};
pub use report::{Failure, RecordReport, RepairRecord, render_report};
pub use voice::{
    Clip, ElevenLabsVoice, KokoroVoice, OpenAiVoice, SayVoice, VoiceProvider, create_voice, create_voice_with, default_voice,
    probe_duration, provider_name,
};
