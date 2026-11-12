export type VoiceProviderId = 'kokoro' | 'say' | 'openai' | 'elevenlabs';

export interface VoiceConfig {
  provider: VoiceProviderId;
  /** Provider voice id: kokoro "af_heart", say "Samantha", openai "alloy", elevenlabs voice id. */
  voice?: string;
  /** Provider model, where the provider has several. */
  model?: string;
  /** 1 = normal speaking rate. */
  speed?: number;
}

/** One synthesized Narration line. */
export interface Clip {
  /** Audio file ffmpeg can read. */
  file: string;
  /** Seconds. */
  duration: number;
}

export interface VoiceProvider {
  readonly id: VoiceProviderId;
  /** Writes `<base>.<ext>` and returns it with its measured duration. */
  synthesize(text: string, base: string): Promise<Clip>;
}
