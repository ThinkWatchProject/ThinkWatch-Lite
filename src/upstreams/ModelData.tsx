import { Fingerprint } from "lucide-react";
import { Button } from "@/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/ui/table";
import { useText } from "@/i18n";
import type { FingerprintReport, ModelDataSource } from "@/generated/tw-api";
import { modelDataText } from "./ModelData.i18n";

export function ModelDataPanel({ rows, failed, auto, onTest }: { rows?: ModelDataSource[]; failed: boolean; auto: boolean; onTest: () => void }) {
  const t = useText(modelDataText);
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
    </section>
  );
}

export function Ranking({ result }: {result: FingerprintReport}) {
  const t = useText(modelDataText);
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
