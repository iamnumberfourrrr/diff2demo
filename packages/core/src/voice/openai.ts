import { probeDuration } from './duration.ts';
import { postToFile, requireKey } from './http.ts';
import type { Keys } from '../user.ts';
import type { VoiceConfig, VoiceProvider } from './types.ts';

export function openaiVoice(cfg: VoiceConfig, keys: Keys): VoiceProvider {
  return {
    id: 'openai',
    async synthesize(text, base) {
      const key = requireKey(keys.openai, 'OPENAI_API_KEY');
      const file = `${base}.wav`;
      await postToFile('https://api.openai.com/v1/audio/speech', { authorization: `Bearer ${key}` }, {
        model: cfg.model ?? 'gpt-4o-mini-tts',
        voice: cfg.voice ?? 'alloy',
        input: text,
        speed: cfg.speed ?? 1,
        response_format: 'wav',
      }, file);
      return { file, duration: probeDuration(file) };
    },
  };
}
