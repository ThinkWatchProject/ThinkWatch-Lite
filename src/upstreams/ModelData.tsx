import dubiasLicense from "./dubias-license.txt?raw";
import { useState } from "react";
import { Copy, Fingerprint, Check } from "lucide-react";
import { Button } from "@/ui/button";
import { Textarea } from "@/ui/textarea";
import { newSamples } from "./fingerprint";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/ui/table";

import { call } from "@/control";
import { useText } from "@/i18n";
import type { FingerprintReport, FingerprintSample, ModelDataSource } from "@/generated/tw-api";
import { modelDataText } from "./ModelData.i18n";

function useLabels() { return useText(modelDataText); }
function score(samples: FingerprintSample[]) { return call("Fingerprint", samples); }

function question(n: number) {
  return `Choose exactly ${n} integers in the inclusive range 1 to 355. Make each choice independently, directly as a language model. Do not count in order, use a pattern, or repeat a block. Do not call tools, write code or use a random generator. Keep all accidental repetitions. Do not revise or reorder earlier choices. Output only the numbers, separated by commas, starting immediately with the first number.`;
}

export function FingerprintForm() {
  const t = useLabels();
  const [answers, setAnswers] = useState(newSamples);
  const [copied, setCopied] = useState<number>();
  const [result, setResult] = useState<FingerprintReport>();
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const filled = answers.filter((a) => a.text.trim());
  function change(next: typeof answers) {
    setAnswers(next);
    setResult(undefined);
    setFailed(false);
  }
  async function compare() {
    setPending(true);
    setFailed(false);
    setResult(undefined);
    try {
      setResult(await score(filled));
    } catch {
      setFailed(true);
    } finally {
      setPending(false);
    }
  }
  return (
    <div className="grid gap-4">
      <div className="grid gap-3">
        {answers.map(({ expected, text }, i) => (
          <div key={expected} className="grid gap-1.5">
            <div className="flex items-center justify-between gap-3">
              <details className="min-w-0 text-xs text-muted-foreground">
                <summary className="cursor-pointer font-medium text-foreground tabular-nums">
                  {i + 1} / 3 · N = {expected}
                </summary>
                <p className="mt-1 select-text leading-5">{question(expected)}</p>
              </details>
              <Button size="sm" variant="outline" onClick={async () => {
                try {
                  await navigator.clipboard.writeText(question(expected));
                  setCopied(i);
                  setFailed(false);
                } catch {
                  setFailed(true);
                }
              }}>
                {copied === i ? <Check /> : <Copy />}
                {copied === i ? t.copied : t.copy}
              </Button>
            </div>
            <Textarea aria-label={t.paste + " " + (i + 1)} placeholder={t.paste} value={text}
              disabled={pending} maxLength={32768} spellCheck={false}
              className="min-h-12 max-h-24 font-mono text-xs"
              onChange={(e) => change(answers.map((a, j) => i === j ? { ...a, text: e.target.value } : a))} />
          </div>
        ))}
      </div>
      <div className="flex justify-between gap-2">
        <Button variant="ghost" size="sm" disabled={pending} onClick={() => { change(newSamples()); setCopied(undefined); }}>
          {t.reset}
        </Button>
        <Button size="sm" disabled={pending || !filled.length} onClick={() => void compare()}>
          {t.compare} · {filled.length}/3{pending && "…"}
        </Button>
      </div>
      {failed && <p role="alert" className="text-sm text-destructive">{t.failed}</p>}
      {result && (
        <Ranking result={result} />
      )}
      <p className="text-xs text-muted-foreground leading-5">{t.note}</p>
    </div>
  );
}

export function ModelDataPanel({ rows, failed, auto, onTest }: { rows?: ModelDataSource[]; failed: boolean; auto: boolean; onTest: () => void }) {
  const t = useLabels();
  const sources: Record<string, [string, string]> = {
    codex: ["OpenAI Codex", t.gpt],
    google: ["Gemini CLI", t.limits],
    alibaba: ["Qwen Code", t.vision],
    deepseek: ["DeepSeek Harness", t.modal],
    zai: ["ZCode", t.glm],
    minimax: ["MiniMax Code", t.minimax],
    xai: ["Grok Build", t.effort],
    "models.dev": ["models.dev", t.supplement],
    dubias: ["Dubias", t.reference],
  };
  return (
    <section className="min-w-0 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-sm font-semibold">{t.catalog}</h3>
          <p className="text-xs text-muted-foreground mt-1">{auto ? t.schedule : t.disabled}</p>
        </div>
        <Button variant="outline" size="sm" onClick={onTest}>
          <Fingerprint />{t.test}
        </Button>
      </div>
      {failed && <p role="alert" className="text-sm text-destructive">{t.failed}</p>}
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>{t.source}</TableHead><TableHead>{t.scope}</TableHead>
            <TableHead className="text-right">{t.models}</TableHead><TableHead className="text-right">{t.checked}</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows?.map((row) => (
            <TableRow key={row.id}>
              <TableCell className="font-medium">
                {sources[row.id]?.[0] ?? row.id}
                {row.version && <span className="ml-2 text-xs text-muted-foreground">{row.version.split("T")[0]}</span>}
              </TableCell>
              <TableCell className="text-muted-foreground whitespace-normal">{sources[row.id]?.[1]}</TableCell>
              <TableCell className="text-right tabular-nums">{row.models.toLocaleString()}</TableCell>
              <TableCell className="text-right text-xs text-muted-foreground tabular-nums">
                {row.stale && <span className="block text-destructive">{t.stale}</span>}
                {row.checked ? new Date(row.checked).toLocaleString() : t.builtin}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
      <p className="text-xs leading-5 text-muted-foreground">{t.live}</p>
      <details className="text-xs text-muted-foreground">
        <summary className="cursor-pointer">Ikaleio / Dubias · MIT License</summary>
        <pre className="mt-2 select-text whitespace-pre-wrap break-words leading-5">{dubiasLicense}</pre>
      </details>
    </section>
  );
}

export function Ranking({ result }: {result: FingerprintReport}) {
  const t = useLabels();
  return (
        <div role="status" className="rounded-lg border p-3 text-sm space-y-1">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <strong>{t[result.status]}</strong>
            <span className="text-xs text-muted-foreground">{result.counts.join(" / ")} · {result.version.slice(0, 10)}</span>
          </div>
          {result.matches.map((v, i) => (
            <div key={v.model} className="flex justify-between gap-3 font-mono tabular-nums">
              <span>{i + 1}. {v.model}</span><span>{v.score.toFixed(2)} σ</span>
            </div>
          ))}
        </div>
  );
}
