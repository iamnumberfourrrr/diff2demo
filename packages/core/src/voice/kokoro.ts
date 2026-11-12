import { existsSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { userDir } from '../user.ts';
import { probeDuration } from './duration.ts';
import type { VoiceConfig, VoiceProvider } from './types.ts';

type Tts = import('kokoro-js').KokoroTTS;
let loading: Promise<Tts> | undefined;

// One model load per process; weights cached under <userDir>/models.
function load(): Promise<Tts> {
  loading ??= (async () => {
    const [{ KokoroTTS }, { env }] = await Promise.all([import('kokoro-js'), import('@huggingface/transformers')]);
    const cacheDir = path.join(userDir(), 'models');
    env.cacheDir = cacheDir; // kokoro-js downloads through transformers.js
    const model = 'onnx-community/Kokoro-82M-v1.0-ONNX';
    if (!existsSync(path.join(cacheDir, model))) console.error(`Downloading the Kokoro voice model (~90 MB, once) to ${cacheDir} …`);
    return KokoroTTS.from_pretrained(model, { dtype: 'q8', device: 'cpu' });
  })();
  loading.catch(() => { loading = undefined; });
  return loading;
}

export function kokoroVoice(cfg: VoiceConfig): VoiceProvider {
  return {
    id: 'kokoro',
    async synthesize(text, base) {
      const tts = await load();
      const audio = await tts.generate(text, { voice: (cfg.voice ?? 'af_heart') as 'af_heart', speed: cfg.speed ?? 1 });
      const file = `${base}.wav`;
      mkdirSync(path.dirname(file), { recursive: true });
      await audio.save(file);
      return { file, duration: probeDuration(file) };
    },
  };
}
