import { probeDuration } from './duration.ts';
import { postToFile, requireKey } from './http.ts';
import type { Keys } from '../user.ts';
import type { VoiceConfig, VoiceProvider } from './types.ts';

const RACHEL = '21m00Tcm4TlvDq8ikWAM'; // public premade voice

export function elevenlabsVoice(cfg: VoiceConfig, keys: Keys): VoiceProvider {
  return {
    id: 'elevenlabs',
    async synthesize(text, base) {
      const key = requireKey(keys.elevenlabs, 'ELEVENLABS_API_KEY');
      const file = `${base}.mp3`;
      const url = `https://api.elevenlabs.io/v1/text-to-speech/${encodeURIComponent(cfg.voice ?? RACHEL)}?output_format=mp3_44100_128`;
      await postToFile(url, { 'xi-api-key': key }, {
        text,
        model_id: cfg.model ?? 'eleven_multilingual_v2',
        voice_settings: { speed: cfg.speed ?? 1 },
      }, file);
      return { file, duration: probeDuration(file) };
    },
  };
}
