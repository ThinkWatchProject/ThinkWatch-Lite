import { call } from "@/control";
import type { FingerprintReport, FingerprintSample } from "@/generated/tw-api";
import { coreText } from "@/i18n/core.i18n";
import { errorText } from "./labels";

export function newSamples(): FingerprintSample[] {
  const start = Math.floor(Math.random() * 41);
  return [0, 13, 27].map((offset) => ({ expected: 292 + (start + offset) % 41, text: "" }));
}

export type Trial = {
  provider: string;
  report?: FingerprintReport;
  error?: string;
};

// Use the same three challenges across providers. Never pool samples from
// different routes, silently retry a billed request, or rank a failed batch.
export async function runFingerprintSuite(
  model: string,
  providers: string[],
  signal: AbortSignal,
  progress: (provider: string, index: number) => void,
  completed: (trial: Trial) => void,
  failure: string,
) {
  const questions = newSamples();
  let index = 0;
  for (const provider of providers) {
    const base = index;
    const replies: FingerprintSample[] = [];
    try {
      let error: string | undefined;
      for (const { expected } of questions) {
        if (signal.aborted) return;
        progress(provider, ++index);
        const r = await call("FingerprintRun", { provider, model, expected });
        if (signal.aborted) return;
        if (!r?.measurement.ok || !r.sample.text) {
          error = r?.measurement.error ? coreText(r.measurement.error) : failure;
          break;
        }
        replies.push(r.sample);
      }
      if (error) {
        completed({ provider, error });
      } else {
        const report = await call("Fingerprint", replies);
        if (!signal.aborted) completed({ provider, report });
      }
    } catch (e) {
      if (!signal.aborted) completed({ provider, error: errorText(e) });
    }
    index = base + questions.length;
  }
}
