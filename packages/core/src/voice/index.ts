import type { Keys } from '../user.ts';
import { elevenlabsVoice } from './elevenlabs.ts';
import { kokoroVoice } from './kokoro.ts';
import { openaiVoice } from './openai.ts';
import { sayVoice } from './say.ts';
import type { VoiceConfig, VoiceProvider } from './types.ts';

export { probeDuration } from './duration.ts';
export type { Clip, VoiceConfig, VoiceProvider, VoiceProviderId } from './types.ts';

export const DEFAULT_VOICE: VoiceConfig = { provider: 'kokoro', voice: 'af_heart', speed: 1 };

export function createVoice(cfg: VoiceConfig, keys: Keys): VoiceProvider {
  switch (cfg.provider) {
    case 'kokoro': return kokoroVoice(cfg);
    case 'say': return sayVoice(cfg);
    case 'openai': return openaiVoice(cfg, keys);
    case 'elevenlabs': return elevenlabsVoice(cfg, keys);
    default: throw new Error(`Unknown voice provider "${(cfg as VoiceConfig).provider}"`);
  }
}
